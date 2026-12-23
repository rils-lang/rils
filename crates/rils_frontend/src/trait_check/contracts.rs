//! Compare trait contracts after resolving types in their declaring modules.
use std::sync::OnceLock;

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn check_contract(
    resolver: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
    requirement: &TraitRequirement,
    target: &Type,
    trait_arguments: &[Type],
    associated_types: &[AssociatedType],
    methods: &[ImplMethod],
    generic_parameters: &[GenericParameter],
    impl_span: crate::Span,
    diagnostics: &mut Vec<AnalysisDiagnostic>,
) -> bool {
    let target = resolver.resolve(target, module);
    let diagnostics_start = diagnostics.len();
    let required = resolver.resolve(
        &Type::Named {
            name: requirement.name.clone(),
            arguments: trait_arguments.to_vec(),
        },
        &requirement.module,
    );
    let completed = resolver.trait_instance(&target, &required);
    let Some(Type::Named {
        arguments: trait_arguments,
        ..
    }) = completed
    else {
        diagnostics.push(AnalysisDiagnostic::error(
            format!(
                "trait `{}` expects {} type arguments, found {}",
                requirement.name,
                requirement.generic_parameters.len(),
                trait_arguments.len()
            ),
            impl_span,
        ));
        return false;
    };
    let mut substitutions = requirement
        .generic_parameters
        .iter()
        .zip(&trait_arguments)
        .map(|(parameter, argument)| (parameter.name.clone(), resolver.resolve(argument, module)))
        .collect::<HashMap<_, _>>();
    substitutions.insert("Self".to_owned(), target.clone());
    let assumptions = generic_parameters
        .iter()
        .map(|parameter| {
            (
                parameter.name.clone(),
                Type::BoundVariable {
                    name: parameter.name.clone(),
                    bounds: parameter
                        .bounds
                        .iter()
                        .map(|bound| resolver.resolve(bound, module))
                        .collect(),
                },
            )
        })
        .collect();
    for bound in &requirement.bounds {
        let bound = resolver
            .resolve(bound, &requirement.module)
            .substitute(&substitutions);
        if resolver.trait_obligation(&target.substitute(&assumptions), &bound)
            != crate::semantic::TraitObligation::Satisfied
        {
            diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "type `{target}` must implement supertrait `{bound}` before implementing `{}`",
                    requirement.name
                ),
                impl_span,
            ));
        }
    }
    check_associated_types(requirement, associated_types, impl_span, diagnostics);
    let mut items = associated_types.to_vec();
    for item in &mut items {
        item.value = item.value.as_ref().map(|ty| resolver.resolve(ty, module));
    }
    for item in &requirement.associated_types {
        if !items.iter().any(|actual| actual.name == item.name) {
            let mut item = item.clone();
            item.value = item.value.as_ref().map(|ty| {
                resolver
                    .resolve(ty, &requirement.module)
                    .substitute(&substitutions)
            });
            items.push(item);
        }
    }
    let context = SignatureContext {
        resolver,
        module,
        requirement,
        required_builtin: false,
        substitutions: &substitutions,
        items: &items,
    };
    check_methods(&context, methods, impl_span, diagnostics);
    diagnostics.len() == diagnostics_start
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check_builtin_methods(
    resolver: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
    trait_name: &str,
    target: &Type,
    trait_arguments: &[Type],
    associated_types: &[AssociatedType],
    methods: &[ImplMethod],
    impl_span: crate::Span,
    diagnostics: &mut Vec<AnalysisDiagnostic>,
) {
    let Some(requirement) = builtin_trait_requirement(trait_name) else {
        return;
    };
    let target = resolver.resolve(target, module);
    let required = Type::Named {
        name: requirement.name.clone(),
        arguments: trait_arguments
            .iter()
            .map(|ty| resolver.resolve(ty, module))
            .collect(),
    };
    let Some(Type::Named {
        arguments: trait_arguments,
        ..
    }) = resolver.trait_instance(&target, &required)
    else {
        return;
    };
    let mut substitutions = requirement
        .generic_parameters
        .iter()
        .zip(&trait_arguments)
        .map(|(parameter, argument)| (parameter.name.clone(), resolver.resolve(argument, module)))
        .collect::<HashMap<_, _>>();
    substitutions.insert("Self".to_owned(), target);
    let mut items = associated_types.to_vec();
    for item in &mut items {
        item.value = item.value.as_ref().map(|ty| resolver.resolve(ty, module));
    }
    let builtin_resolver = crate::semantic::DeclarationTypeResolver::builtin_default();
    for item in &requirement.associated_types {
        if !items.iter().any(|actual| actual.name == item.name) {
            let mut item = item.clone();
            item.value = item.value.as_ref().map(|ty| {
                resolver.resolve_canonical(
                    &builtin_resolver.resolve(ty, &[]).substitute(&substitutions),
                )
            });
            items.push(item);
        }
    }
    let context = SignatureContext {
        resolver,
        module,
        requirement,
        required_builtin: true,
        substitutions: &substitutions,
        items: &items,
    };
    check_methods(&context, methods, impl_span, diagnostics);
}

fn builtin_trait_requirement(trait_name: &str) -> Option<&'static TraitRequirement> {
    let canonical = crate::standard_library::builtin_trait_name(trait_name)?;
    static REQUIREMENTS: OnceLock<HashMap<&'static str, TraitRequirement>> = OnceLock::new();
    REQUIREMENTS
        .get_or_init(|| {
            rils_builtins::BUILTINS
                .iter()
                .filter(|declaration| {
                    declaration.kind == rils_builtins::BuiltinKind::Trait
                        && rils_builtins::callable_trait_kind(declaration.path).is_none()
                })
                .filter_map(|declaration| {
                    let source = declaration.source?;
                    let tokens = rils_syntax::lex(source).ok()?;
                    let program = rils_syntax::parser::parse_builtin_declarations(tokens).ok()?;
                    program
                        .statements
                        .into_iter()
                        .find_map(|statement| match statement {
                            Stmt::Trait {
                                generic_parameters,
                                bounds,
                                associated_types,
                                methods,
                                ..
                            } => Some((
                                declaration.path,
                                TraitRequirement {
                                    name: declaration.path.to_owned(),
                                    module: Vec::new(),
                                    generic_parameters,
                                    bounds,
                                    associated_types,
                                    methods,
                                },
                            )),
                            _ => None,
                        })
                })
                .collect()
        })
        .get(canonical)
}

fn check_associated_types(
    requirement: &TraitRequirement,
    implementations: &[AssociatedType],
    impl_span: crate::Span,
    diagnostics: &mut Vec<AnalysisDiagnostic>,
) {
    for required in &requirement.associated_types {
        let Some(implementation) = implementations
            .iter()
            .find(|implementation| implementation.name == required.name)
        else {
            if required.value.is_none() {
                diagnostics.push(AnalysisDiagnostic::error(
                    format!(
                        "impl of trait `{}` is missing associated type `{}`",
                        requirement.name, required.name
                    ),
                    impl_span,
                ));
            }
            continue;
        };
        if implementation.generic_parameters.len() != required.generic_parameters.len() {
            diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "associated type `{}` has the wrong number of generic parameters",
                    required.name
                ),
                implementation.span,
            ));
        }
    }
    if let Some(extra) = implementations.iter().find(|implementation| {
        !requirement
            .associated_types
            .iter()
            .any(|required| required.name == implementation.name)
    }) {
        diagnostics.push(AnalysisDiagnostic::error(
            format!(
                "associated type `{}` is not a member of trait `{}`",
                extra.name, requirement.name
            ),
            extra.span,
        ));
    }
}

pub(super) fn check_builtin_associated_types(
    trait_name: &str,
    implementations: &[AssociatedType],
    impl_span: crate::Span,
    diagnostics: &mut Vec<AnalysisDiagnostic>,
) {
    let Some(declaration) = crate::standard_library::builtin_trait_name(trait_name)
        .and_then(rils_builtins::builtin)
        .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
    else {
        return;
    };
    for required in declaration
        .members
        .iter()
        .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::AssociatedType)
    {
        if !implementations
            .iter()
            .any(|implementation| implementation.name == required.name)
        {
            diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "impl of trait `{trait_name}` is missing associated type `{}`",
                    required.name
                ),
                impl_span,
            ));
        }
    }
}

fn check_methods(
    context: &SignatureContext<'_>,
    methods: &[ImplMethod],
    impl_span: crate::Span,
    diagnostics: &mut Vec<AnalysisDiagnostic>,
) -> bool {
    let requirement = context.requirement;
    let diagnostics_start = diagnostics.len();
    for required in &requirement.methods {
        let Some(implementation) = methods.iter().find(|method| method.name == required.name)
        else {
            let has_native_default = crate::standard_library::builtin_trait_name(&requirement.name)
                .and_then(|trait_name| rils_builtins::builtin_member(trait_name, &required.name))
                .is_some_and(|member| !member.required && member.native_bridge);
            if required.body.is_some() || has_native_default {
                continue;
            }
            diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "impl of trait `{}` is missing method `{}`",
                    requirement.name, required.name
                ),
                impl_span,
            ));
            continue;
        };
        if !method_signature_matches(required, implementation, context) {
            diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "method `{}` does not match its trait signature",
                    required.name
                ),
                implementation.span,
            ));
        }
    }
    if let Some(extra) = methods.iter().find(|method| {
        !requirement
            .methods
            .iter()
            .any(|required| required.name == method.name)
    }) {
        diagnostics.push(AnalysisDiagnostic::error(
            format!(
                "method `{}` is not a member of trait `{}`",
                extra.name, requirement.name
            ),
            extra.span,
        ));
    }
    diagnostics.len() == diagnostics_start
}

fn method_signature_matches(
    required: &TraitMethod,
    implementation: &ImplMethod,
    context: &SignatureContext<'_>,
) -> bool {
    let mut substitutions = context.substitutions.clone();
    let mut actual_bindings = context.actual_bindings();
    for (index, (parameter, actual)) in required
        .generic_parameters
        .iter()
        .zip(&implementation.generic_parameters)
        .enumerate()
    {
        let variable = Type::Variable(format!("__rils_trait_method_parameter_{index}"));
        substitutions.insert(parameter.name.clone(), variable.clone());
        actual_bindings.insert(actual.name.clone(), variable);
    }
    required.generic_parameters.len() == implementation.generic_parameters.len()
        && required.parameters.len() == implementation.parameters.len()
        && required
            .generic_parameters
            .iter()
            .zip(&implementation.generic_parameters)
            .all(|(required, actual)| {
                required
                    .bounds
                    .iter()
                    .map(|ty| context.normalize_required(ty, &substitutions))
                    .collect::<Vec<_>>()
                    == actual
                        .bounds
                        .iter()
                        .map(|ty| context.normalize_actual(ty, &actual_bindings))
                        .collect::<Vec<_>>()
            })
        && required
            .parameters
            .iter()
            .zip(&implementation.parameters)
            .all(|(required, actual)| {
                (required.name == "self") == (actual.name == "self")
                    && required
                        .type_annotation
                        .as_ref()
                        .map(|ty| context.normalize_required(ty, &substitutions))
                        == actual
                            .type_annotation
                            .as_ref()
                            .map(|ty| context.normalize_actual(ty, &actual_bindings))
            })
        && required
            .return_type
            .as_ref()
            .map(|ty| context.normalize_required(ty, &substitutions))
            .unwrap_or(Type::Unit)
            == implementation
                .return_type
                .as_ref()
                .map(|ty| context.normalize_actual(ty, &actual_bindings))
                .unwrap_or(Type::Unit)
}

struct SignatureContext<'a> {
    resolver: &'a crate::semantic::DeclarationTypeResolver,
    module: &'a [String],
    requirement: &'a TraitRequirement,
    required_builtin: bool,
    substitutions: &'a HashMap<String, Type>,
    items: &'a [AssociatedType],
}

impl SignatureContext<'_> {
    fn actual_bindings(&self) -> HashMap<String, Type> {
        HashMap::from([("Self".into(), self.substitutions["Self"].clone())])
    }

    fn normalize_required(&self, ty: &Type, bindings: &HashMap<String, Type>) -> Type {
        let ty = if self.required_builtin {
            crate::semantic::DeclarationTypeResolver::builtin_default().resolve(ty, &[])
        } else {
            self.resolver.resolve(ty, &self.requirement.module)
        };
        let ty = crate::trait_defaults::resolve_associated_type(
            ty,
            &self.substitutions["Self"],
            &self.requirement.name,
            self.items,
        );
        self.resolver.resolve_canonical(&ty.substitute(bindings))
    }

    fn normalize_actual(&self, ty: &Type, bindings: &HashMap<String, Type>) -> Type {
        let ty = self.resolver.resolve(ty, self.module);
        let ty = crate::trait_defaults::resolve_associated_type(
            ty,
            &self.substitutions["Self"],
            &self.requirement.name,
            self.items,
        );
        self.resolver.resolve_canonical(&ty.substitute(bindings))
    }
}
