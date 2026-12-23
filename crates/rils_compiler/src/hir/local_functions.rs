//! Local function lowering: direct captureless functions, minimal closures,
//! and concrete monomorphization of local generic functions.

use std::{collections::HashMap, rc::Rc};

use crate::ast::{Block, Expr, GenericParameter, Parameter};

use super::*;

#[derive(Clone)]
pub(super) struct LocalGenericTemplate<'a> {
    pub(super) id: FunctionId,
    pub(super) declaration: FunctionDeclaration<'a>,
    pub(super) outer_captures: Vec<(String, LocalId)>,
    pub(super) capture_mutability: Vec<bool>,
    pub(super) capture_types: Vec<Type>,
    pub(super) direct_functions: Vec<(String, FunctionId)>,
    pub(super) outer_templates: Vec<(String, Rc<LocalGenericTemplate<'a>>)>,
    pub(super) outer_type_bindings: HashMap<String, Type>,
    pub(super) outer_type_bounds: HashMap<String, Vec<Type>>,
    pub(super) namespace: String,
    pub(super) self_type: Option<Type>,
}

fn remap_template<'a>(
    template: &LocalGenericTemplate<'a>,
    local_map: &HashMap<LocalId, LocalId>,
) -> Rc<LocalGenericTemplate<'a>> {
    let outer_captures = template
        .outer_captures
        .iter()
        .map(|(name, local)| {
            (
                name.clone(),
                *local_map
                    .get(local)
                    .expect("captured outer local is mapped into child capture slot"),
            )
        })
        .collect();
    let outer_templates = template
        .outer_templates
        .iter()
        .map(|(name, nested)| (name.clone(), remap_template(nested, local_map)))
        .collect();
    Rc::new(LocalGenericTemplate {
        id: template.id,
        declaration: template.declaration.clone(),
        outer_captures,
        capture_mutability: template.capture_mutability.clone(),
        capture_types: template.capture_types.clone(),
        direct_functions: template.direct_functions.clone(),
        outer_templates,
        outer_type_bindings: template.outer_type_bindings.clone(),
        outer_type_bounds: template.outer_type_bounds.clone(),
        namespace: template.namespace.clone(),
        self_type: template.self_type.clone(),
    })
}

impl<'a> FunctionLowerer<'a> {
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors the fields of Stmt::Function without allocating an intermediate wrapper"
    )]
    pub(super) fn lower_local_function(
        &mut self,
        name: &'a str,
        name_span: Span,
        generic_parameters: &'a [GenericParameter],
        parameters: &'a [Parameter],
        return_type: Option<&'a Type>,
        body: &'a Block,
        span: Span,
    ) -> Result<Option<HirStatement>, CompileError> {
        let free = captures::collect(
            name,
            parameters,
            body,
            &self.scopes,
            self.pattern_ids,
            self.typeck_results,
        );
        let qualified_name = if self.namespace.is_empty() {
            format!("${name}@{}", span.start)
        } else {
            format!("{}::${name}@{}", self.namespace, span.start)
        };

        if !generic_parameters.is_empty() {
            let template_id = self.generated.next_id.get();
            self.generated.next_id.set(template_id + 1);
            for &(_, local) in &free.locals {
                self.captured.insert(local);
            }
            let capture_mutability = free
                .locals
                .iter()
                .map(|(_, local)| self.mutable[*local])
                .collect();
            let capture_types = free
                .locals
                .iter()
                .map(|(_, local)| self.local_types[*local].clone())
                .collect();
            let template = Rc::new(LocalGenericTemplate {
                id: template_id,
                declaration: FunctionDeclaration {
                    owner_parameter_count: 0,
                    generic_parameters: generic_parameters.to_vec(),
                    name,
                    name_span,
                    qualified_name,
                    parameters,
                    return_type,
                    body,
                    span,
                    exported: false,
                    self_type: self.self_type.clone(),
                    trait_type: None,
                    source_method: None,
                },
                outer_captures: free.locals,
                capture_mutability,
                capture_types,
                direct_functions: free.direct_functions,
                outer_templates: free.templates,
                outer_type_bindings: self.type_bindings.clone(),
                outer_type_bounds: self.type_bounds.clone(),
                namespace: self.namespace.clone(),
                self_type: self.self_type.clone(),
            });
            self.scopes
                .last_mut()
                .unwrap()
                .insert(name.to_owned(), ScopedBinding::GenericTemplate(template));
            return Ok(None);
        }

        let function = self.generated.next_id.get();
        self.generated.next_id.set(function + 1);

        if free.locals.is_empty() {
            self.scopes
                .last_mut()
                .unwrap()
                .insert(name.to_owned(), ScopedBinding::DirectFunction(function));
            let mut child = self.child_lowerer();
            child.in_function = true;
            child.capture_count = 0;
            child.scopes[0].insert(name.to_owned(), ScopedBinding::DirectFunction(function));
            for (direct_name, direct_id) in free.direct_functions {
                child.scopes[0].insert(direct_name, ScopedBinding::DirectFunction(direct_id));
            }
            let empty_map = HashMap::new();
            for (template_name, template) in free.templates {
                child.scopes[0].insert(
                    template_name,
                    ScopedBinding::GenericTemplate(remap_template(&template, &empty_map)),
                );
            }
            child.type_bindings = self.type_bindings.clone();
            child.type_bounds = self.type_bounds.clone();
            let lowered = child.lower_function(FunctionDeclaration {
                owner_parameter_count: 0,
                generic_parameters: Vec::new(),
                name,
                name_span,
                qualified_name,
                parameters,
                return_type,
                body,
                span,
                exported: false,
                self_type: self.self_type.clone(),
                trait_type: None,
                source_method: None,
            })?;
            self.generated
                .functions
                .borrow_mut()
                .push((function, lowered));
            return Ok(None);
        }

        let closure_param_types: Vec<Type> = parameters
            .iter()
            .map(|parameter| {
                parameter
                    .type_annotation
                    .as_ref()
                    .map(|ty| self.signature_type(ty))
                    .or_else(|| {
                        let definition = self
                            .def_map
                            .definition_at(parameter.span)
                            .filter(|def| def.name == parameter.name)?;
                        definition
                            .inferred_type
                            .as_ref()
                            .filter(|ty| ty.is_type_witness())
                            .map(|ty| self.resolved_signature_type(ty))
                    })
                    .unwrap_or(Type::Unit)
            })
            .collect();
        let closure_return_type = return_type
            .map(|ty| self.signature_type(ty))
            .or_else(|| {
                let definition = self
                    .def_map
                    .definition_at(name_span)
                    .filter(|def| def.name == name)?;
                match definition.inferred_type.as_ref()? {
                    Type::Function { return_type, .. } if return_type.is_type_witness() => {
                        Some(self.resolved_signature_type(return_type))
                    }
                    _ => None,
                }
            })
            .unwrap_or_else(|| self.statements_result_type(&body.statements));
        let closure_type = Type::function(closure_param_types, closure_return_type);

        let local = self.mutable.len();
        self.mutable.push(false);
        self.local_types.push(closure_type);
        self.scopes
            .last_mut()
            .unwrap()
            .insert(name.to_owned(), ScopedBinding::Local(local));

        let mut captured = free.locals;
        if free.references_self {
            captured.push((name.to_owned(), local));
        }
        let captures = captured.iter().map(|(_, local)| *local).collect::<Vec<_>>();
        self.captured.extend(captures.iter().copied());

        let local_map = captures
            .iter()
            .enumerate()
            .map(|(capture, &outer)| (outer, capture))
            .collect::<HashMap<_, _>>();
        let mut child = self.child_lowerer();
        child.in_function = true;
        child.capture_count = captures.len();
        child.mutable = captures.iter().map(|local| self.mutable[*local]).collect();
        child.local_types = captures
            .iter()
            .map(|local| self.local_types[*local].clone())
            .collect();
        for (capture, (capture_name, _)) in captured.into_iter().enumerate() {
            child.scopes[0].insert(capture_name, ScopedBinding::Local(capture));
        }
        for (direct_name, direct_id) in free.direct_functions {
            child.scopes[0].insert(direct_name, ScopedBinding::DirectFunction(direct_id));
        }
        for (template_name, template) in free.templates {
            child.scopes[0].insert(
                template_name,
                ScopedBinding::GenericTemplate(remap_template(&template, &local_map)),
            );
        }
        child.type_bindings = self.type_bindings.clone();
        child.type_bounds = self.type_bounds.clone();
        let lowered = child.lower_function(FunctionDeclaration {
            owner_parameter_count: 0,
            generic_parameters: Vec::new(),
            name,
            name_span,
            qualified_name,
            parameters,
            return_type,
            body,
            span,
            exported: false,
            self_type: self.self_type.clone(),
            trait_type: None,
            source_method: None,
        })?;
        self.local_types[local] =
            Type::function(lowered.parameter_types.clone(), lowered.return_type.clone());
        self.generated
            .functions
            .borrow_mut()
            .push((function, lowered));
        Ok(Some(HirStatement::DefineFunction {
            local,
            function,
            captures,
            span,
        }))
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors the fields of Expr::Closure without allocating an intermediate wrapper"
    )]
    pub(super) fn lower_closure(
        &mut self,
        expression: &'a Expr,
        is_move: bool,
        parameters: &'a [Parameter],
        return_type: Option<&'a Type>,
        body: &'a Block,
        span: Span,
    ) -> Result<HirExpression, CompileError> {
        let free = captures::collect(
            "",
            parameters,
            body,
            &self.scopes,
            self.pattern_ids,
            self.typeck_results,
        );
        let qualified_name = if self.namespace.is_empty() {
            format!("$closure@{}", span.start)
        } else {
            format!("{}::$closure@{}", self.namespace, span.start)
        };
        let inferred_return_type = return_type.map(|ty| self.signature_type(ty)).or_else(|| {
            let expr_type = self.expression_type(expression)?;
            match expr_type {
                Type::Function { return_type, .. } if return_type.is_type_witness() => {
                    Some(self.resolved_signature_type(&return_type))
                }
                _ => None,
            }
        });

        let function = self.generated.next_id.get();
        self.generated.next_id.set(function + 1);

        if free.locals.is_empty() {
            let mut child = self.child_lowerer();
            child.in_function = true;
            child.capture_count = 0;
            child.return_type = inferred_return_type;
            for (direct_name, direct_id) in free.direct_functions {
                child.scopes[0].insert(direct_name, ScopedBinding::DirectFunction(direct_id));
            }
            let empty_map = HashMap::new();
            for (template_name, template) in free.templates {
                child.scopes[0].insert(
                    template_name,
                    ScopedBinding::GenericTemplate(remap_template(&template, &empty_map)),
                );
            }
            child.type_bindings = self.type_bindings.clone();
            child.type_bounds = self.type_bounds.clone();
            let lowered = child.lower_function(FunctionDeclaration {
                owner_parameter_count: 0,
                generic_parameters: Vec::new(),
                name: "<closure>",
                name_span: span,
                qualified_name,
                parameters,
                return_type,
                body,
                span,
                exported: false,
                self_type: self.self_type.clone(),
                trait_type: None,
                source_method: None,
            })?;
            self.generated
                .functions
                .borrow_mut()
                .push((function, lowered));
            return Ok(HirExpression::Function { function, span });
        }

        let (move_statements, captures, local_map) = if is_move {
            let mut statements = Vec::with_capacity(free.locals.len());
            let mut captures = Vec::with_capacity(free.locals.len());
            let mut local_map = HashMap::with_capacity(free.locals.len());
            for (capture_index, (_, outer_local)) in free.locals.iter().enumerate() {
                let moved_local = self.mutable.len();
                self.mutable.push(self.mutable[*outer_local]);
                self.local_types
                    .push(self.local_types[*outer_local].clone());
                self.captured.insert(moved_local);
                statements.push(HirStatement::Let {
                    definition: None,
                    local: moved_local,
                    initializer: HirExpression::Local {
                        local: *outer_local,
                        span,
                    },
                    span,
                });
                captures.push(moved_local);
                local_map.insert(*outer_local, capture_index);
            }
            (Some(statements), captures, local_map)
        } else {
            let captures = free
                .locals
                .iter()
                .map(|(_, local)| *local)
                .collect::<Vec<_>>();
            self.captured.extend(captures.iter().copied());
            let local_map = captures
                .iter()
                .enumerate()
                .map(|(capture, &outer)| (outer, capture))
                .collect::<HashMap<_, _>>();
            (None, captures, local_map)
        };

        let mut child = self.child_lowerer();
        child.in_function = true;
        child.capture_count = captures.len();
        child.return_type = inferred_return_type;
        child.mutable = captures.iter().map(|local| self.mutable[*local]).collect();
        child.local_types = captures
            .iter()
            .map(|local| self.local_types[*local].clone())
            .collect();
        for (capture, (capture_name, _)) in free.locals.into_iter().enumerate() {
            child.scopes[0].insert(capture_name, ScopedBinding::Local(capture));
        }
        for (direct_name, direct_id) in free.direct_functions {
            child.scopes[0].insert(direct_name, ScopedBinding::DirectFunction(direct_id));
        }
        for (template_name, template) in free.templates {
            child.scopes[0].insert(
                template_name,
                ScopedBinding::GenericTemplate(remap_template(&template, &local_map)),
            );
        }
        child.type_bindings = self.type_bindings.clone();
        child.type_bounds = self.type_bounds.clone();
        let lowered = child.lower_function(FunctionDeclaration {
            owner_parameter_count: 0,
            generic_parameters: Vec::new(),
            name: "<closure>",
            name_span: span,
            qualified_name,
            parameters,
            return_type,
            body,
            span,
            exported: false,
            self_type: self.self_type.clone(),
            trait_type: None,
            source_method: None,
        })?;
        let closure_type =
            Type::function(lowered.parameter_types.clone(), lowered.return_type.clone());
        self.generated
            .functions
            .borrow_mut()
            .push((function, lowered));
        let create = HirExpression::CreateClosure {
            function,
            captures,
            span,
        };
        if let Some(mut statements) = move_statements {
            statements.push(HirStatement::Expression {
                expression: create,
                terminated: false,
                span,
            });
            Ok(HirExpression::Block {
                statements,
                result_type: closure_type,
                span,
            })
        } else {
            Ok(create)
        }
    }

    pub(super) fn call_local_generic(
        &mut self,
        template: &Rc<LocalGenericTemplate<'a>>,
        call: &'a Expr,
        callee: &'a Expr,
        arguments: &'a [Expr],
    ) -> Result<HirExpression, CompileError> {
        let arg_types = arguments
            .iter()
            .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown))
            .collect::<Vec<_>>();
        let expected = self.expression_type(call);
        let explicit = match callee {
            Expr::GenericPath { arguments, .. } => arguments.as_slice(),
            _ => &[],
        };
        let function = self.instantiate_local_generic(
            template,
            &arg_types,
            expected.as_ref(),
            explicit,
            call.span(),
        )?;
        let lowered_arguments = arguments
            .iter()
            .map(|argument| self.expression(argument))
            .collect::<Result<Vec<_>, _>>()?;
        if template.outer_captures.is_empty() {
            Ok(HirExpression::Call {
                function,
                arguments: lowered_arguments,
                span: call.span(),
            })
        } else {
            let captures = template
                .outer_captures
                .iter()
                .map(|(_, local)| *local)
                .collect();
            Ok(HirExpression::CallValue {
                callee: Box::new(HirExpression::CreateClosure {
                    function,
                    captures,
                    span: callee.span(),
                }),
                arguments: lowered_arguments,
                span: call.span(),
            })
        }
    }

    pub(super) fn local_generic_value(
        &self,
        template: &Rc<LocalGenericTemplate<'a>>,
        expression: &'a Expr,
    ) -> Result<HirExpression, CompileError> {
        let signature = self.expression_type(expression);
        let (arguments, expected) = match &signature {
            Some(Type::Function {
                parameters,
                return_type,
            }) => (
                parameters.as_deref().unwrap_or(&[]),
                Some(return_type.as_ref()),
            ),
            _ => (&[][..], None),
        };
        let explicit = match expression {
            Expr::GenericPath { arguments, .. } => arguments.as_slice(),
            _ => &[],
        };
        let function = self.instantiate_local_generic(
            template,
            arguments,
            expected,
            explicit,
            expression.span(),
        )?;
        if template.outer_captures.is_empty() {
            Ok(HirExpression::Function {
                function,
                span: expression.span(),
            })
        } else {
            let captures = template
                .outer_captures
                .iter()
                .map(|(_, local)| *local)
                .collect();
            Ok(HirExpression::CreateClosure {
                function,
                captures,
                span: expression.span(),
            })
        }
    }

    fn instantiate_local_generic(
        &self,
        template: &Rc<LocalGenericTemplate<'a>>,
        arguments: &[Type],
        expected: Option<&Type>,
        explicit: &[Type],
        span: Span,
    ) -> Result<FunctionId, CompileError> {
        let declaration = &template.declaration;
        let mut child = self.child_lowerer();
        child.in_function = true;
        child.namespace = template.namespace.clone();
        child.self_type = template.self_type.clone();
        child.type_bounds = template.outer_type_bounds.clone();
        for parameter in &declaration.generic_parameters {
            child
                .type_bounds
                .insert(parameter.name.clone(), parameter.bounds.clone());
        }

        let mut bindings = template.outer_type_bindings.clone();
        for parameter in &declaration.generic_parameters {
            bindings.insert(parameter.name.clone(), Type::Unknown);
        }
        if !explicit.is_empty() && explicit.len() != declaration.generic_parameters.len() {
            return Err(CompileError::new(
                format!(
                    "`{}` expects {} type arguments, found {}",
                    declaration.name,
                    declaration.generic_parameters.len(),
                    explicit.len()
                ),
                span,
            ));
        }
        for (parameter, ty) in declaration.generic_parameters.iter().zip(explicit) {
            bindings.insert(parameter.name.clone(), self.signature_type(ty));
        }
        for (parameter, actual) in declaration.parameters.iter().zip(arguments) {
            child.type_bindings = bindings
                .iter()
                .filter(|(_, ty)| ty.is_concrete_type())
                .map(|(name, ty)| (name.clone(), ty.clone()))
                .collect();
            if let Some(ty) = &parameter.type_annotation {
                crate::types::infer_generic_arguments(
                    &child.signature_type(ty),
                    actual,
                    &mut bindings,
                )
                .map_err(|message| {
                    CompileError::new(
                        format!(
                            "{message} for parameter `{}` of `{}`",
                            parameter.name, declaration.qualified_name
                        ),
                        span,
                    )
                })?;
            }
        }
        if let (Some(result), Some(expected)) = (declaration.return_type, expected)
            && expected.is_concrete_type()
        {
            child.type_bindings = bindings
                .iter()
                .filter(|(_, ty)| ty.is_concrete_type())
                .map(|(name, ty)| (name.clone(), ty.clone()))
                .collect();
            crate::types::infer_generic_arguments(
                &child.signature_type(result),
                expected,
                &mut bindings,
            )
            .map_err(|message| CompileError::new(message, span))?;
        }
        rils_frontend::semantic::infer_callable_generics(
            &declaration.generic_parameters,
            &mut bindings,
            |bound, known| child.signature_type(&bound.substitute(known)),
        )
        .map_err(|message| {
            CompileError::new(
                format!(
                    "{message} in callable bounds of `{}`",
                    declaration.qualified_name
                ),
                span,
            )
        })?;
        child.type_bindings = bindings
            .iter()
            .filter(|(_, ty)| ty.is_concrete_type())
            .map(|(name, ty)| (name.clone(), ty.clone()))
            .collect();
        let types = declaration
            .generic_parameters
            .iter()
            .map(|parameter| {
                let ty = bindings.get(&parameter.name).expect("declared parameter");
                if !ty.is_concrete_type() {
                    return Err(CompileError::unsupported(
                        format!(
                            "cannot infer concrete type argument `{}` for `{}`",
                            parameter.name, declaration.name
                        ),
                        span,
                    ));
                }
                for bound in &parameter.bounds {
                    let required = child.signature_type(bound).substitute(&bindings);
                    if let Some(signature) =
                        rils_frontend::semantic::callable_contract_signature(&required)
                    {
                        if ty != &signature {
                            return Err(CompileError::new(
                                format!(
                                    "type `{ty}` does not implement required trait `{required}`"
                                ),
                                span,
                            ));
                        }
                        continue;
                    }
                    if self.declaration_types.trait_obligation(ty, &required)
                        != rils_frontend::semantic::TraitObligation::Satisfied
                    {
                        return Err(CompileError::new(
                            format!("type `{ty}` does not implement required trait `{required}`"),
                            span,
                        ));
                    }
                }
                Ok(ty.clone())
            })
            .collect::<Result<Vec<_>, CompileError>>()?;

        let key = (template.id, types.clone());
        if let Some(instance) = self.generated.instances.borrow().get(&key) {
            return Ok(*instance);
        }
        if let Some(body) = self
            .def_map
            .resolution(declaration.name_span)
            .and_then(|definition| self.def_map.body(definition))
            && let Some(constraints) = self.generated.shared_projections.get(&body)
        {
            for constraint in constraints {
                if let Some(diagnostic) = rils_frontend::check_shared_projection(
                    self.declaration_types,
                    constraint,
                    &bindings,
                ) {
                    return Err(CompileError::new(diagnostic.message, diagnostic.span));
                }
            }
        }
        let depth = self.generated.instance_depth.get();
        if depth >= 64 || self.generated.instances.borrow().len() >= 4096 {
            return Err(CompileError::unsupported(
                "generic instantiation limit exceeded; recursive calls must converge on concrete instances",
                span,
            ));
        }

        let instance = self.generated.next_id.get();
        self.generated.next_id.set(instance + 1);
        self.generated.instances.borrow_mut().insert(key, instance);
        self.generated.instance_depth.set(depth + 1);

        let local_map = template
            .outer_captures
            .iter()
            .enumerate()
            .map(|(capture, (_, outer))| (*outer, capture))
            .collect::<HashMap<_, _>>();
        child.capture_count = template.outer_captures.len();
        child.mutable = template.capture_mutability.clone();
        child.local_types = template.capture_types.clone();
        for (capture, (capture_name, _)) in template.outer_captures.iter().enumerate() {
            child.scopes[0].insert(capture_name.clone(), ScopedBinding::Local(capture));
        }
        for (direct_name, direct_id) in &template.direct_functions {
            child.scopes[0].insert(
                direct_name.clone(),
                ScopedBinding::DirectFunction(*direct_id),
            );
        }
        for (nested_name, nested_template) in &template.outer_templates {
            child.scopes[0].insert(
                nested_name.clone(),
                ScopedBinding::GenericTemplate(remap_template(nested_template, &local_map)),
            );
        }
        child.scopes[0].insert(
            declaration.name.to_owned(),
            ScopedBinding::GenericTemplate(remap_template(template, &local_map)),
        );
        child.type_bindings = bindings;

        let result = stacker::maybe_grow(1024 * 1024, 8 * 1024 * 1024, || {
            child.lower_function(declaration.clone())
        });
        self.generated.instance_depth.set(depth);
        let mut lowered = result?;
        if lowered
            .parameter_types
            .iter()
            .chain(std::iter::once(&lowered.return_type))
            .any(|ty| !ty.is_concrete_type())
        {
            return Err(CompileError::new(
                format!(
                    "cannot resolve concrete signature for `{}`",
                    declaration.name
                ),
                span,
            ));
        }
        lowered.name = format!(
            "{}::<{}>",
            declaration.qualified_name,
            types
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
        lowered.exported = false;
        self.generated
            .functions
            .borrow_mut()
            .push((instance, lowered));
        Ok(instance)
    }

    fn child_lowerer(&self) -> Self {
        FunctionLowerer::new(
            self.functions,
            self.types,
            self.type_definitions,
            self.host_functions,
            self.host_methods,
            self.host_contract,
            self.expression_ids,
            self.pattern_ids,
            self.typeck_results,
            self.def_map,
            self.declaration_types,
            self.resolved_definitions,
            self.trait_callables,
            self.generated.clone(),
        )
    }
}
