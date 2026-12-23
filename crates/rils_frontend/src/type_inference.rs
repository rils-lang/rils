mod patterns;
mod records;
mod resolution;
mod scalar_patterns;

use std::collections::{HashMap, HashSet};

use crate::{
    ExprId, SourceId,
    ast::{
        BinaryOp, Block, EnumVariant, Expr, Literal, Parameter, Pattern, Program, Stmt, UnaryOp,
    },
    source::Span,
    types::{FunctionSignature, Type, merge_types},
};

mod associated_methods;
mod calls;
mod constructors;
mod expected;
mod expressions;
mod generic_members;
mod numeric;
mod operators;
mod statements;

#[derive(Clone, Debug)]
pub(crate) struct RawTypeHint {
    pub position: usize,
    pub span: Span,
    pub ty: Type,
    pub prefix: &'static str,
}

/// Keep insertion sites in source traversal order. Later uses can still
/// constrain a binding after its declaration has been visited.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum HintSite {
    Binding(Span),
    Return { name: Span, position: usize },
}

#[derive(Default)]
pub(crate) struct InferenceResult {
    pub binding_types: HashMap<Span, Type>,
    pub resolved_patterns: HashMap<crate::PatternId, std::sync::Arc<Pattern>>,
    pub inference_diagnostics: Vec<(Span, crate::analysis::AnalysisDiagnostic)>,
    pub pattern_diagnostics: Vec<crate::analysis::AnalysisDiagnostic>,
    pub expression_types_by_id: HashMap<ExprId, Type>,
    pub implicit_reborrows: HashMap<ExprId, bool>,
    pub bound_receivers: HashMap<ExprId, Type>,
    pub sum_constructors: HashMap<ExprId, &'static str>,
    pub hints: Vec<RawTypeHint>,
    pub expression_ids: crate::semantic::ExpressionIdentityMap,
}

#[derive(Clone)]
struct Binding {
    ty: Type,
    constructor: Option<&'static str>,
}

#[derive(Clone, Default)]
struct TypeDefinition {
    generic_parameters: Vec<String>,
    fields: HashMap<String, Type>,
    variants: HashMap<String, VariantDefinition>,
    methods: HashMap<crate::semantic::SourceMethodId, Type>,
    method_receivers: HashMap<crate::semantic::SourceMethodId, Type>,
    implemented_traits: HashSet<String>,
    associated_types: HashMap<(String, String), Type>,
}

#[derive(Clone)]
enum VariantDefinition {
    Unit,
    Tuple(Vec<Type>),
    Record(HashMap<String, Type>),
}

fn qualified_type_name(prefix: &[String], name: &str) -> String {
    crate::semantic::source_type_path(prefix, name)
}

pub(crate) fn infer_with_host_functions_and_host_types(
    program: &Program,
    source: SourceId,
    host_functions: &HashMap<String, FunctionSignature>,
    host_type_resolutions: &crate::HostTypeResolutionResults,
    host_contract: Option<&rils_host::HostContract>,
    declarations: (&mut crate::semantic::DeclarationTypeResolver, &[String]),
    analysis: &crate::analysis::DocumentAnalysis,
) -> InferenceResult {
    const MAX_SIGNATURE_PASSES: usize = 8;
    let (declaration_types, module_path) = declarations;
    for pass in 0..MAX_SIGNATURE_PASSES {
        let inferencer = Inferencer::new(
            program,
            source,
            host_functions,
            host_type_resolutions,
            host_contract,
            (declaration_types, module_path),
            analysis,
        );
        let (result, updated_declarations, needs_repass) = inferencer.run(program);
        *declaration_types = updated_declarations;
        if !needs_repass || pass + 1 == MAX_SIGNATURE_PASSES {
            return result;
        }
    }
    unreachable!()
}

struct Inferencer<'a> {
    pending_inherent_bounds: HashMap<ExprId, associated_methods::PendingInherentBounds>,
    patterns: &'a crate::TypeckResults,
    pending_patterns: Vec<scalar_patterns::PendingPattern>,
    value_bindings: Vec<(String, Span, Span)>,
    hint_sites: Vec<HintSite>,
    value_expressions: Vec<(ExprId, Span, &'static str)>,
    unresolved: std::collections::BTreeMap<ExprId, (Span, crate::analysis::AnalysisDiagnostic)>,
    scopes: Vec<HashMap<String, Binding>>,
    inferred_bindings: Vec<HashMap<String, (Span, Option<ExprId>)>>,
    borrow_targets: HashMap<ExprId, ExprId>,
    types: HashMap<String, TypeDefinition>,
    variant_references: HashSet<Span>,
    result: InferenceResult,
    expression_ids: crate::semantic::ExpressionIdentityMap,
    pattern_ids: crate::semantic::PatternIdentityMap,
    numeric_parents: HashMap<ExprId, ExprId>,
    numeric_fixed: HashMap<ExprId, Type>,
    host_functions: HashMap<String, FunctionSignature>,
    host_types: crate::HostTypeResolutionView<'a>,
    declaration_types: crate::semantic::DeclarationTypeResolver,
    module_path: Vec<String>,
    function_bindings: crate::semantic::FunctionReferences,
    loop_breaks: Vec<Option<Vec<Type>>>,
    used_unknown_signature: bool,
    refined_declaration_signature: bool,
}

impl<'a> Inferencer<'a> {
    fn new(
        program: &Program,
        source: SourceId,
        host_functions: &HashMap<String, FunctionSignature>,
        host_type_resolutions: &'a crate::HostTypeResolutionResults,
        host_contract: Option<&rils_host::HostContract>,
        declarations: (&crate::semantic::DeclarationTypeResolver, &[String]),
        analysis: &'a crate::analysis::DocumentAnalysis,
    ) -> Self {
        let mut globals = HashMap::new();
        for definition in rils_builtins::STANDARD_NATIVE_MACROS {
            if definition.target.is_empty() {
                continue;
            }
            let declaration =
                rils_builtins::macro_function(definition.target).expect("macro declaration");
            let signature = crate::standard_library::standard_function_signature(declaration.path)
                .expect("macro signature");
            globals.insert(
                definition.target.into(),
                Binding {
                    constructor: None,
                    ty: signature.as_type(),
                },
            );
        }
        for name in rils_builtins::builtin_module_members("prelude") {
            if let Some(ty) = crate::standard_library::standard_variant_type(name) {
                globals.insert(
                    (*name).into(),
                    Binding {
                        constructor: constructors::standard_constructor(name),
                        ty,
                    },
                );
            }
        }
        for (name, signature) in host_functions {
            if !name.contains("::") {
                let mut ty = signature.as_type();
                if (signature.return_type == Type::Unknown
                    || signature
                        .parameters
                        .as_ref()
                        .is_some_and(|params| params.contains(&Type::Unknown)))
                    && let Some(decl) = declarations.0.function(name, &[])
                {
                    ty = decl.signature;
                }
                globals.insert(
                    name.clone(),
                    Binding {
                        constructor: None,
                        ty,
                    },
                );
            }
        }
        for integer in crate::types::IntegerType::ALL {
            globals.insert(
                integer.name().into(),
                Binding {
                    constructor: None,
                    ty: Type::Integer(integer),
                },
            );
        }
        for float in [crate::types::FloatType::F32, crate::types::FloatType::F64] {
            globals.insert(
                float.name().into(),
                Binding {
                    constructor: None,
                    ty: Type::Float(float),
                },
            );
        }

        let expression_ids = crate::semantic::ExpressionIdentityMap::allocate(program, source);
        let pattern_ids = crate::semantic::PatternIdentityMap::allocate(program, source);
        let mut inferencer = Self {
            pending_inherent_bounds: HashMap::new(),
            patterns: &analysis.typeck_results,
            pending_patterns: Vec::new(),
            value_bindings: Vec::new(),
            hint_sites: Vec::new(),
            value_expressions: Vec::new(),
            unresolved: Default::default(),
            scopes: vec![globals],
            inferred_bindings: vec![HashMap::new()],
            borrow_targets: HashMap::new(),
            types: HashMap::new(),
            variant_references: analysis
                .symbols
                .iter()
                .filter(|symbol| !symbol.is_definition && symbol.kind == crate::SymbolKind::Variant)
                .map(|symbol| symbol.span)
                .collect(),
            result: InferenceResult::default(),
            expression_ids,
            pattern_ids,
            numeric_parents: HashMap::new(),
            numeric_fixed: HashMap::new(),
            host_functions: host_functions.clone(),
            declaration_types: declarations.0.clone(),
            module_path: declarations.1.to_vec(),
            function_bindings: crate::semantic::FunctionReferences::new(&analysis.symbols),
            host_types: crate::HostTypeResolutionView::new(program, source, host_type_resolutions),
            loop_breaks: Vec::new(),
            used_unknown_signature: false,
            refined_declaration_signature: false,
        };
        inferencer.collect_host_type_definitions(host_contract);
        inferencer.collect_type_definitions(&program.statements, &mut declarations.1.to_vec());
        inferencer
    }

    fn collect_host_type_definitions(&mut self, host: Option<&rils_host::HostContract>) {
        let Some(host) = host else {
            return;
        };
        for declaration in host.types() {
            let Some(host_enum) = declaration.enum_definition.as_ref() else {
                continue;
            };
            let mut definition = TypeDefinition::default();
            definition.variants.extend(
                host_enum
                    .variants
                    .keys()
                    .cloned()
                    .map(|variant| (variant, VariantDefinition::Unit)),
            );
            if host_enum.flags {
                definition.implemented_traits.insert("BitFlags".into());
            }
            self.types.insert(declaration.name.clone(), definition);
        }
    }

    fn syntax_type(&self, ty: &Type) -> Type {
        let bounds = self
            .scopes
            .iter()
            .flat_map(|scope| scope.iter())
            .filter_map(|(name, binding)| {
                if let Type::BoundVariable { bounds, .. } = &binding.ty {
                    Some((name.clone(), bounds.clone()))
                } else {
                    None
                }
            })
            .collect();
        let ty = self.declaration_types.qualify_projections(
            &self.host_types.resolved_type(ty),
            &bounds,
            &self.module_path,
        );
        self.declaration_types.resolve(&ty, &self.module_path)
    }

    fn optional_syntax_type(&self, ty: Option<&Type>) -> Type {
        ty.map_or(Type::Unknown, |ty| self.syntax_type(ty))
    }

    fn impl_parameter_type(&self, parameter: &Parameter, target: &Type) -> Type {
        let ty = match parameter.type_annotation.as_ref() {
            Some(ty) => resolve_impl_self(&self.syntax_type(ty), target),
            None if parameter.name == "self" => target.clone(),
            None => Type::Unknown,
        };
        let bindings = self
            .scopes
            .iter()
            .flat_map(|scope| scope.iter())
            .filter(|(_, binding)| matches!(binding.ty, Type::BoundVariable { .. }))
            .map(|(name, binding)| (name.clone(), binding.ty.clone()))
            .collect();
        ty.substitute(&bindings)
    }

    fn run(
        mut self,
        program: &Program,
    ) -> (
        InferenceResult,
        crate::semantic::DeclarationTypeResolver,
        bool,
    ) {
        let mut returns = Vec::new();
        self.statements(&program.statements, &mut returns);
        let needs_repass = self.used_unknown_signature && self.refined_declaration_signature;
        let binding_spans = self
            .result
            .binding_types
            .keys()
            .copied()
            .collect::<Vec<_>>();
        for span in binding_spans {
            if let Some(ty) = self.result.binding_types.get(&span).cloned() {
                let resolved = self.resolve_type(&ty);
                self.result.binding_types.insert(span, resolved);
            }
        }
        let expression_ids = self
            .result
            .expression_types_by_id
            .keys()
            .copied()
            .collect::<Vec<_>>();
        for id in expression_ids {
            if let Some(ty) = self.result.expression_types_by_id.get(&id).cloned() {
                let resolved = self.resolve_type(&ty);
                self.result.expression_types_by_id.insert(id, resolved);
            }
        }
        let mut seen_hints = HashSet::new();
        self.result.hints = self
            .hint_sites
            .iter()
            .filter_map(|site| {
                if !seen_hints.insert(*site) {
                    return None;
                }
                let (span, position, ty, prefix) = match *site {
                    HintSite::Binding(span) => {
                        (span, span.end, &self.result.binding_types[&span], ": ")
                    }
                    HintSite::Return { name, position } => {
                        let Type::Function { return_type, .. } = &self.result.binding_types[&name]
                        else {
                            return None;
                        };
                        (name, position, return_type.as_ref(), " -> ")
                    }
                };
                (ty.is_type_witness() && is_known(ty)).then(|| RawTypeHint {
                    span,
                    position,
                    ty: ty.clone(),
                    prefix,
                })
            })
            .collect();
        self.check_pending_inherent_bounds();
        self.result
            .inference_diagnostics
            .extend(std::mem::take(&mut self.unresolved).into_values());
        for (id, span, subject) in std::mem::take(&mut self.value_expressions) {
            if !self.result.expression_types_by_id[&id].is_type_witness() {
                let diagnostic = crate::analysis::AnalysisDiagnostic::error(
                    format!("cannot infer the type of {subject}"),
                    span,
                );
                self.result.inference_diagnostics.push((span, diagnostic));
            }
        }
        for (name, span, initializer) in &self.value_bindings {
            let ty = &self.result.binding_types[span];
            if !ty.is_type_witness() {
                let message = if name.starts_with("#rils_") {
                    format!("cannot infer the type in macro expression (inferred `{ty}`)")
                } else {
                    format!("cannot infer the type of binding `{name}` (inferred `{ty}`)")
                };
                let error = crate::analysis::AnalysisDiagnostic::error(message, *span);
                self.result
                    .inference_diagnostics
                    .push((*initializer, error));
            }
        }
        self.finish_scalar_patterns();
        self.result.expression_ids = self.expression_ids;
        (self.result, self.declaration_types, needs_repass)
    }

    fn collect_type_definitions(&mut self, statements: &[Stmt], prefix: &mut Vec<String>) {
        for statement in statements {
            match statement {
                Stmt::Module {
                    name,
                    statements: Some(statements),
                    ..
                } => {
                    prefix.push(name.clone());
                    self.module_path.push(name.clone());
                    self.collect_type_definitions(statements, prefix);
                    self.module_path.pop();
                    prefix.pop();
                }
                Stmt::Struct {
                    name,
                    generic_parameters,
                    fields,
                    ..
                } => {
                    let definition = TypeDefinition {
                        generic_parameters: generic_parameters
                            .iter()
                            .map(|parameter| parameter.name.clone())
                            .collect(),
                        fields: fields
                            .iter()
                            .map(|field| {
                                (
                                    field.name.clone(),
                                    self.declaration_types.resolve(
                                        &self.host_types.resolved_type(&field.type_annotation),
                                        prefix,
                                    ),
                                )
                            })
                            .collect(),
                        variants: HashMap::new(),
                        methods: HashMap::new(),
                        method_receivers: HashMap::new(),
                        implemented_traits: HashSet::new(),
                        associated_types: HashMap::new(),
                    };
                    let qualified = qualified_type_name(prefix, name);
                    self.types.insert(qualified, definition);
                }
                Stmt::Enum {
                    name,
                    generic_parameters,
                    variants,
                    ..
                } => {
                    let mut definition = TypeDefinition {
                        generic_parameters: generic_parameters
                            .iter()
                            .map(|parameter| parameter.name.clone())
                            .collect(),
                        ..TypeDefinition::default()
                    };
                    for variant in variants {
                        let (variant_name, payload) = match variant {
                            EnumVariant::Unit { name, .. } => (name, VariantDefinition::Unit),
                            EnumVariant::Tuple { name, fields, .. } => (
                                name,
                                VariantDefinition::Tuple(
                                    fields.iter().map(|field| self.syntax_type(field)).collect(),
                                ),
                            ),
                            EnumVariant::Record { name, fields, .. } => (
                                name,
                                VariantDefinition::Record(
                                    fields
                                        .iter()
                                        .map(|field| {
                                            (
                                                field.name.clone(),
                                                self.syntax_type(&field.type_annotation),
                                            )
                                        })
                                        .collect(),
                                ),
                            ),
                        };
                        definition.variants.insert(variant_name.clone(), payload);
                    }
                    let qualified = qualified_type_name(prefix, name);
                    self.types.insert(qualified, definition);
                }
                Stmt::Impl {
                    target,
                    trait_name,
                    trait_arguments,
                    generic_parameters,
                    associated_types,
                    methods,
                    span,
                    ..
                } => {
                    let target = self.syntax_type(target);
                    let Type::Named { name, .. } = &target else {
                        continue;
                    };
                    let Some(definition) = self.types.get_mut(name) else {
                        continue;
                    };
                    if let Some(trait_name) = trait_name {
                        definition.implemented_traits.insert(trait_name.clone());
                        for associated in associated_types {
                            if let Some(value) = &associated.value {
                                definition.associated_types.insert(
                                    (trait_name.clone(), associated.name.clone()),
                                    self.declaration_types.resolve(
                                        &self.host_types.resolved_type(value),
                                        &self.module_path,
                                    ),
                                );
                            }
                        }
                    }
                    for method in methods {
                        let mut bounds = generic_parameters
                            .iter()
                            .chain(&method.generic_parameters)
                            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
                            .collect::<HashMap<_, _>>();
                        let bound_types = bounds
                            .iter()
                            .filter(|(_, bounds)| !bounds.is_empty())
                            .map(|(name, bounds)| {
                                (
                                    name.clone(),
                                    Type::BoundVariable {
                                        name: name.clone(),
                                        bounds: bounds.clone(),
                                    },
                                )
                            })
                            .collect();
                        if let Some(name) = trait_name {
                            bounds.insert(
                                "Self".into(),
                                vec![Type::Named {
                                    name: name.clone(),
                                    arguments: trait_arguments.clone(),
                                }],
                            );
                        }
                        let signature_type = |ty: &Type| {
                            let ty = self.declaration_types.qualify_projections(
                                &self.host_types.resolved_type(ty).substitute(&bound_types),
                                &bounds,
                                &self.module_path,
                            );
                            let ty = self.declaration_types.resolve(&ty, &self.module_path);
                            resolve_impl_self(&ty, &target)
                        };
                        let receiver = method
                            .parameters
                            .first()
                            .filter(|parameter| parameter.name == "self")
                            .map(|parameter| {
                                parameter
                                    .type_annotation
                                    .as_ref()
                                    .map_or_else(|| target.clone(), signature_type)
                            });
                        let inferred_signature = self
                            .declaration_types
                            .inherent_method_signature_by_definition(method.name_span);
                        let (inferred_parameters, inferred_return) = match inferred_signature {
                            Some(Type::Function {
                                parameters: Some(params),
                                return_type,
                            }) => (Some(params), Some(*return_type)),
                            _ => (None, None),
                        };
                        let parameters = method
                            .parameters
                            .iter()
                            .filter(|parameter| parameter.name != "self")
                            .enumerate()
                            .map(|(index, parameter)| {
                                parameter.type_annotation.as_ref().map_or_else(
                                    || {
                                        inferred_parameters
                                            .as_ref()
                                            .and_then(|params| params.get(index))
                                            .cloned()
                                            .unwrap_or(Type::Unknown)
                                    },
                                    signature_type,
                                )
                            })
                            .collect();
                        let function = Type::function(
                            parameters,
                            method.return_type.as_ref().map_or_else(
                                || inferred_return.unwrap_or(Type::Unknown),
                                signature_type,
                            ),
                        );
                        let method_id = crate::semantic::SourceMethodId::new(
                            *span,
                            trait_name.as_deref().unwrap_or_default(),
                            &method.name,
                        );
                        definition.methods.insert(method_id.clone(), function);
                        if let Some(receiver) = receiver {
                            definition.method_receivers.insert(method_id, receiver);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn field_type(&self, object_type: &Type, field: &str) -> Type {
        if let Some(owner) = crate::standard_library::builtin_owner_name(object_type)
            && let Some(member) = rils_builtins::builtin_member(owner, field)
            && !crate::standard_library::builtin_member_receiver_available(object_type, member)
        {
            return Type::Unknown;
        }
        if let Some(member) = self.bound_member_type(object_type, field) {
            return member;
        }
        if let Type::Named { name, .. } = object_type
            && !self
                .types
                .get(name)
                .is_some_and(|definition| definition.fields.contains_key(field))
            && let Some(ty) = self
                .declaration_types
                .record_fields(object_type)
                .and_then(|fields| fields.into_iter().find(|(name, _)| name == field))
                .map(|(_, ty)| ty)
        {
            return ty;
        }
        if !self.declaration_types.has_field(object_type, field)
            && let Some(member) = self.selected_member_type(object_type, field, true)
        {
            return member;
        }
        if let Some(member) = self.blanket_member_type(object_type, field) {
            return member;
        }
        if let Type::Reference { inner, .. } = object_type {
            let inner_member = self.field_type(inner, field);
            if inner_member != Type::Unknown {
                return inner_member;
            }
            return self
                .native_trait_member_type(object_type, field)
                .unwrap_or(Type::Unknown);
        }
        if let Type::Integer(integer) = object_type
            && let Some(intrinsic) = rils_builtins::integer_method(field)
        {
            return crate::standard_library::integer_intrinsic_type(intrinsic, *integer);
        }
        if let Type::Float(float) = object_type
            && let Some(intrinsic) = rils_builtins::float_method(field)
        {
            return crate::standard_library::float_intrinsic_type(intrinsic, *float);
        }
        if let Type::Tuple(elements) = object_type {
            if let Some(ty) = field
                .parse::<usize>()
                .ok()
                .and_then(|index| elements.get(index))
                .cloned()
            {
                return ty;
            }
        }
        if let Some(member) = crate::standard_library::builtin_member_type(object_type, field) {
            return self.declaration_types.resolve_canonical(&member);
        }
        if field == "clone"
            && !matches!(object_type, Type::Str | Type::Slice(_))
            && crate::standard_library::builtin_owner_name(object_type).is_some()
            && (self.declaration_types.deref_target(object_type).is_none()
                || self
                    .declaration_types
                    .implements_trait(object_type, "core::clone::Clone"))
            && let Some(member) =
                crate::standard_library::builtin_trait_member_type("Clone", object_type, field)
        {
            // Infer Self from the receiver. Whether its concrete type satisfies
            // Clone is a trait constraint, not a reason to erase the result type.
            return member;
        }
        if let Type::Named { name, arguments } = object_type
            && let Some(definition) = self.types.get(name)
            && let Some(ty) = definition.fields.get(field)
        {
            // Exported free functions can share a field's name and take this
            // type as their first parameter. They must not shadow real fields.
            let substitutions = definition
                .generic_parameters
                .iter()
                .cloned()
                .zip(arguments.iter().cloned())
                .collect();
            return ty.substitute(&substitutions);
        }
        if let Type::Named { name, arguments } = object_type
            && arguments.is_empty()
            && let Some(signature) = self.host_functions.get(&format!("{name}::{field}"))
        {
            return match signature.parameters.as_ref() {
                Some(parameters) => FunctionSignature::fixed(
                    parameters.iter().skip(1).cloned().collect(),
                    signature.return_type.clone(),
                ),
                None => FunctionSignature::variadic(signature.return_type.clone()),
            }
            .as_type();
        }
        let Type::Named { name, .. } = object_type else {
            return self
                .native_trait_member_type(object_type, field)
                .or_else(|| self.deref_field_type(object_type, field))
                .unwrap_or(Type::Unknown);
        };
        self.declaration_types
            .source_method_instance(object_type, field)
            .and_then(|instance| {
                self.types
                    .get(name)
                    .and_then(|definition| definition.methods.get(&instance.source_method))
                    .or(instance.signature.as_ref())
                    .map(|signature| signature.substitute(&instance.bindings))
            })
            .or_else(|| {
                let candidates = crate::standard_library::builtin_trait_default_candidates(
                    field,
                    |trait_name| self.has_declared_trait(object_type, trait_name),
                );
                let [(trait_name, _)] = candidates.as_slice() else {
                    return None;
                };
                crate::standard_library::builtin_trait_member_type(trait_name, object_type, field)
                    .map(|ty| self.syntax_type(&ty))
            })
            .or_else(|| self.blanket_member_type(object_type, field))
            .or_else(|| self.native_trait_member_type(object_type, field))
            .or_else(|| self.deref_field_type(object_type, field))
            .unwrap_or(Type::Unknown)
    }

    fn deref_field_type(&self, object_type: &Type, field: &str) -> Option<Type> {
        let mut current = self.declaration_types.deref_target(object_type)?;
        let mut visited = std::collections::HashSet::new();
        visited.insert(object_type.to_string());
        for _ in 0..32 {
            if !visited.insert(current.to_string()) {
                break;
            }
            let member = self.field_type(&current, field);
            if member != Type::Unknown {
                return Some(member);
            }
            let Some(next) = self.declaration_types.deref_step(&current) else {
                break;
            };
            current = next;
        }
        None
    }

    fn iterable_item_type(&self, iterable_type: &Type) -> Type {
        let bound = match iterable_type {
            Type::Variable(name) => self
                .lookup(name)
                .map(|binding| &binding.ty)
                .unwrap_or(iterable_type),
            _ => iterable_type,
        };
        let projected = self.declaration_types.resolve_canonical(&Type::Associated {
            base: Box::new(bound.clone()),
            trait_name: Some("core::iter::IntoIterator".into()),
            trait_arguments: Vec::new(),
            name: "Item".into(),
            arguments: Vec::new(),
        });
        if !matches!(projected, Type::Associated { .. }) {
            return projected;
        }
        if matches!(bound, Type::BoundVariable { .. })
            && self
                .declaration_types
                .implements_trait(bound, "core::iter::IntoIterator")
        {
            return projected;
        }
        match iterable_type {
            Type::Reference { inner, .. } => self.iterable_item_type(inner),
            Type::Array { element, .. } | Type::ArrayParameter { element, .. } => {
                (**element).clone()
            }
            _ => crate::standard_library::builtin_into_iterator_item_type(iterable_type)
                .unwrap_or(Type::Unknown),
        }
    }

    pub(super) fn is_receiverless_trait_path(&self, callee: &Expr) -> bool {
        let (segments, owner_arguments) = match callee {
            Expr::Path { segments, .. } => (segments, &[][..]),
            Expr::GenericPath {
                segments,
                owner_arguments,
                ..
            } => (segments, owner_arguments.as_slice()),
            _ => return false,
        };
        let Some((method, owner)) = segments.split_last().filter(|(_, owner)| !owner.is_empty())
        else {
            return false;
        };
        let required = self.declaration_types.resolve(
            &Type::Named {
                name: owner.join("::"),
                arguments: owner_arguments
                    .iter()
                    .map(|ty| self.syntax_type(ty))
                    .collect(),
            },
            &self.module_path,
        );
        let Type::Named { name, .. } = &required else {
            return false;
        };
        self.declaration_types.trait_parameters(name).is_some()
            && self
                .declaration_types
                .trait_receiver_mode(&required, method)
                .is_none()
    }

    pub(super) fn member_generic_parameter_names(
        &self,
        object_type: &Type,
        member: &str,
    ) -> Option<Vec<String>> {
        let (target, _) = self
            .declaration_types
            .resolve_member_target(object_type, member);
        let target = self
            .bound_receiver(&target)
            .unwrap_or_else(|| self.declaration_types.resolve_canonical(&target));
        if let Some(instance) = self
            .declaration_types
            .source_method_instance(&target, member)
            && !instance.method_parameters.is_empty()
        {
            return Some(
                instance
                    .method_parameters
                    .into_iter()
                    .map(|p| p.name)
                    .collect(),
            );
        }
        if let Some((_, method, _)) = self
            .declaration_types
            .builtin_inherent_impl_match(&target, member)
            && !method.generic_parameters.is_empty()
        {
            return Some(
                method
                    .generic_parameters
                    .iter()
                    .map(|p| p.name.clone())
                    .collect(),
            );
        }
        if let Type::BoundVariable { bounds, .. } = &target {
            let candidates = self
                .declaration_types
                .bound_member_candidates(bounds, &target, member);
            if let [(owner, _)] = candidates.as_slice()
                && let Some(params) = self
                    .declaration_types
                    .trait_method_parameters(owner, member)
                && !params.is_empty()
            {
                return Some(params.into_iter().map(|p| p.name).collect());
            }
        }
        if let Some(builtin) = crate::standard_library::builtin_member_for_type(&target, member)
            && !builtin.type_parameters.is_empty()
        {
            return Some(
                builtin
                    .type_parameters
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect(),
            );
        }
        let defaults = crate::standard_library::builtin_trait_default_candidates(member, |owner| {
            self.declaration_types.implements_trait(&target, owner)
                || self.has_declared_trait(&target, owner)
        });
        if let [(trait_name, _)] = defaults.as_slice()
            && let Some(params) = self
                .declaration_types
                .trait_method_parameters(&Type::named(*trait_name), member)
            && !params.is_empty()
        {
            return Some(params.into_iter().map(|p| p.name).collect());
        }
        if let Some(candidates) = self.declaration_types.member_candidates(&target, member) {
            let eligible = candidates
                .iter()
                .filter(|(_, status)| *status == crate::semantic::TraitObligation::Satisfied)
                .collect::<Vec<_>>();
            if let [(required, _)] = eligible.as_slice()
                && let Some(params) = self
                    .declaration_types
                    .trait_method_parameters(required, member)
                && !params.is_empty()
            {
                return Some(params.into_iter().map(|p| p.name).collect());
            }
        }
        None
    }

    fn define_binding(&mut self, name: &str, span: Span, binding: Binding) {
        self.inferred_bindings
            .last_mut()
            .expect("scope exists")
            .remove(name);
        self.result.binding_types.insert(span, binding.ty.clone());
        self.scopes
            .last_mut()
            .expect("scope exists")
            .insert(name.into(), binding);
    }

    fn track_inferred_binding(
        &mut self,
        name: &str,
        span: Span,
        origin: Span,
        initializer: Option<ExprId>,
    ) {
        self.value_bindings.push((name.to_owned(), span, origin));
        self.inferred_bindings
            .last_mut()
            .expect("scope exists")
            .insert(name.to_owned(), (span, initializer));
    }

    fn lookup(&self, name: &str) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn with_scope_value<T>(&mut self, action: impl FnOnce(&mut Self) -> T) -> T {
        self.scopes.push(HashMap::new());
        self.inferred_bindings.push(HashMap::new());
        let result = action(self);
        self.scopes.pop();
        self.inferred_bindings.pop();
        result
    }
}

fn resolve_impl_self(ty: &Type, target: &Type) -> Type {
    match ty {
        Type::Named { name, arguments } if name == "Self" && arguments.is_empty() => target.clone(),
        Type::Option(inner) => Type::Option(Box::new(resolve_impl_self(inner, target))),
        Type::Result(ok, error) => Type::Result(
            Box::new(resolve_impl_self(ok, target)),
            Box::new(resolve_impl_self(error, target)),
        ),
        Type::Tuple(elements) => Type::Tuple(
            elements
                .iter()
                .map(|element| resolve_impl_self(element, target))
                .collect(),
        ),
        Type::Array { element, length } => Type::Array {
            element: Box::new(resolve_impl_self(element, target)),
            length: *length,
        },
        Type::Reference { mutable, inner } => Type::Reference {
            mutable: *mutable,
            inner: Box::new(resolve_impl_self(inner, target)),
        },
        Type::Function {
            parameters,
            return_type,
        } => Type::Function {
            parameters: parameters.as_ref().map(|parameters| {
                parameters
                    .iter()
                    .map(|parameter| resolve_impl_self(parameter, target))
                    .collect()
            }),
            return_type: Box::new(resolve_impl_self(return_type, target)),
        },
        Type::Named { name, arguments } => Type::Named {
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| resolve_impl_self(argument, target))
                .collect(),
        },
        Type::ConstrainedTrait {
            name,
            arguments,
            bindings,
        } => Type::ConstrainedTrait {
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| resolve_impl_self(argument, target))
                .collect(),
            bindings: bindings
                .iter()
                .map(|(item, ty)| (item.clone(), resolve_impl_self(ty, target)))
                .collect(),
        },
        Type::Associated {
            base,
            trait_name,
            trait_arguments,
            name,
            arguments,
        } => Type::Associated {
            base: Box::new(resolve_impl_self(base, target)),
            trait_name: trait_name.clone(),
            trait_arguments: trait_arguments
                .iter()
                .map(|argument| resolve_impl_self(argument, target))
                .collect(),
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| resolve_impl_self(argument, target))
                .collect(),
        },
        other => other.clone(),
    }
}

fn literal_type(literal: &Literal, id: ExprId) -> Type {
    match literal {
        Literal::Unit => Type::Unit,
        Literal::Bool(_) => Type::Bool,
        Literal::I8(_) => Type::Integer(crate::types::IntegerType::I8),
        Literal::I16(_) => Type::Integer(crate::types::IntegerType::I16),
        Literal::I32(_) => Type::I32,
        Literal::I64(_) => Type::Integer(crate::types::IntegerType::I64),
        Literal::I128(_) => Type::Integer(crate::types::IntegerType::I128),
        Literal::Isize(_) => Type::Integer(crate::types::IntegerType::Isize),
        Literal::U8(_) => Type::Integer(crate::types::IntegerType::U8),
        Literal::U16(_) => Type::Integer(crate::types::IntegerType::U16),
        Literal::U32(_) => Type::Integer(crate::types::IntegerType::U32),
        Literal::U64(_) => Type::Integer(crate::types::IntegerType::U64),
        Literal::U128(_) => Type::Integer(crate::types::IntegerType::U128),
        Literal::Usize(_) => Type::USIZE,
        Literal::F32(_) => Type::Float(crate::types::FloatType::F32),
        Literal::F64(_) => Type::F64,
        Literal::Char(_) => Type::Char,
        Literal::Integer(_) => Type::IntegerInference(id),
        Literal::Float(_) => Type::FloatInference(id),
        Literal::String(_) => Type::str_ref(),
    }
}

fn function_call_result(function: &Type, arguments: &[Type]) -> Type {
    let Type::Function {
        parameters,
        return_type,
    } = function
    else {
        return Type::Unknown;
    };
    let mut substitutions = HashMap::new();
    if let Some(parameters) = parameters {
        if parameters.len() != arguments.len() {
            return Type::Unknown;
        }
        for (expected, actual) in parameters.iter().zip(arguments) {
            infer_type_variables(expected, actual, &mut substitutions);
        }
    }
    return_type.substitute(&substitutions)
}

fn infer_type_variables(expected: &Type, actual: &Type, substitutions: &mut HashMap<String, Type>) {
    // Static checking reports conflicts; inference only commits consistent bindings
    // so a mismatched compound/callable argument cannot partially overwrite earlier
    // type variables.
    if let Type::BoundVariable { bounds, .. } = expected {
        for bound in bounds {
            if let Some(signature) = crate::semantic::callable_contract_signature(bound) {
                let mut candidate = substitutions.clone();
                if crate::types::infer_generic_arguments(&signature, actual, &mut candidate).is_ok()
                {
                    *substitutions = candidate;
                }
            }
        }
    }
    let mut candidate = substitutions.clone();
    if crate::types::infer_generic_arguments(expected, actual, &mut candidate).is_ok() {
        *substitutions = candidate;
    }
}

fn is_known(ty: &Type) -> bool {
    match ty {
        Type::Unknown => false,
        Type::Option(inner) => is_known(inner),
        Type::Result(ok, error) => is_known(ok) && is_known(error),
        Type::Reference { inner, .. } => is_known(inner),
        Type::Function {
            parameters: Some(parameters),
            return_type,
        } => parameters.iter().all(is_known) && is_known(return_type),
        Type::Function {
            parameters: None, ..
        } => false,
        Type::Named { arguments, .. } => arguments.iter().all(is_known),
        Type::ConstrainedTrait {
            arguments,
            bindings,
            ..
        } => arguments.iter().all(is_known) && bindings.iter().all(|(_, ty)| is_known(ty)),
        _ => true,
    }
}
