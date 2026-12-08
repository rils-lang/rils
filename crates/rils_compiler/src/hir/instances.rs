//! Instantiate user function templates at typed call sites before MIR lowering.

use super::*;

pub(super) type FunctionInstances = HashMap<(FunctionId, Vec<Type>), FunctionId>;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn instantiate_bound_method(
        &self,
        method: MethodInfo,
        object: &Expr,
        call: &Expr,
        arguments: &[Expr],
    ) -> Result<FunctionId, CompileError> {
        let owner = self.expression_type(object).unwrap_or(Type::Unknown);
        let (member, explicit) = match call {
            Expr::Call { callee, .. } => match callee.as_ref() {
                Expr::Member {
                    name, arguments, ..
                } => (Some(name.as_str()), arguments.as_slice()),
                _ => (None, &[][..]),
            },
            Expr::Member {
                name, arguments, ..
            } => (Some(name.as_str()), arguments.as_slice()),
            _ => (None, &[][..]),
        };
        let owner = member.map_or_else(
            || owner.clone(),
            |member| {
                self.declaration_types
                    .resolve_member_target(&owner, member)
                    .0
            },
        );
        let mut actual = Vec::new();
        if let Some(receiver) = method.receiver {
            actual.push(match receiver {
                ReceiverMode::Owned => owner.clone(),
                ReceiverMode::Reference { mutable } => Type::Reference {
                    mutable,
                    inner: Box::new(owner.clone()),
                },
            });
        }
        actual.extend(
            arguments
                .iter()
                .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown)),
        );
        let expected = self.expression_type(call);
        let result = if let Some(Type::Function {
            parameters,
            return_type,
        }) = &expected
        {
            if matches!(call, Expr::Member { .. }) {
                actual.extend(parameters.as_deref().unwrap_or(&[]).iter().cloned());
                Some(return_type.as_ref())
            } else {
                expected.as_ref()
            }
        } else {
            expected.as_ref()
        };
        self.instantiate_with_owner(
            method.function,
            &actual,
            result,
            explicit,
            Some(&owner),
            call.span(),
        )
    }
    fn instance_lowerer(&self) -> FunctionLowerer<'a> {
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

    pub(super) fn instantiate_function(
        &self,
        function: FunctionId,
        arguments: &[Type],
        expected: Option<&Type>,
        explicit: &[Type],
        span: Span,
    ) -> Result<FunctionId, CompileError> {
        self.instantiate_with_owner(function, arguments, expected, explicit, None, span)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "owner and method inference have separate inputs"
    )]
    pub(super) fn instantiate_with_owner(
        &self,
        function: FunctionId,
        arguments: &[Type],
        expected: Option<&Type>,
        explicit: &[Type],
        owner: Option<&Type>,
        span: Span,
    ) -> Result<FunctionId, CompileError> {
        let Some(declaration) = self.generated.templates.get(&function) else {
            return Ok(function);
        };
        let mut child = self.instance_lowerer();
        child.namespace = declaration
            .qualified_name
            .rsplit_once("::")
            .map_or_else(String::new, |(namespace, _)| namespace.to_owned());
        child.self_type = declaration.self_type.clone();
        child.type_bounds = declaration
            .generic_parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
            .collect();
        if let Some(required) = &declaration.trait_type {
            child
                .type_bounds
                .insert("Self".into(), vec![required.clone()]);
        }

        let mut bindings = declaration
            .generic_parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), Type::Unknown))
            .collect::<HashMap<_, _>>();
        let method_parameters =
            &declaration.generic_parameters[declaration.owner_parameter_count..];
        if !explicit.is_empty() && explicit.len() != method_parameters.len() {
            return Err(CompileError::new(
                format!(
                    "`{}` expects {} type arguments, found {}",
                    declaration.name,
                    method_parameters.len(),
                    explicit.len()
                ),
                span,
            ));
        }
        for (parameter, ty) in method_parameters.iter().zip(explicit) {
            bindings.insert(parameter.name.clone(), self.signature_type(ty));
        }
        if let (Some(template), Some(owner)) = (&declaration.self_type, owner) {
            crate::types::infer_generic_arguments(
                &child.signature_type(template),
                owner,
                &mut bindings,
            )
            .map_err(|message| CompileError::new(message, span))?;
        }
        for (parameter, actual) in declaration.parameters.iter().zip(arguments) {
            child.type_bindings = bindings
                .iter()
                .filter(|(_, ty)| ty.is_concrete_type())
                .map(|(name, ty)| (name.clone(), ty.clone()))
                .collect();
            let annotation = parameter
                .type_annotation
                .clone()
                .or_else(|| (parameter.name == "self").then(|| Type::named("Self")));
            if let Some(ty) = &annotation {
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
        if let (Some(result), Some(expected)) = (declaration.return_type, expected) {
            child.type_bindings = bindings
                .iter()
                .filter(|(_, ty)| ty.is_concrete_type())
                .map(|(name, ty)| (name.clone(), ty.clone()))
                .collect();
            let resolved_result = child.signature_type(result);
            if let (Type::Result(ok_pat, _), Type::Result(ok_act, err_act)) =
                (&resolved_result, expected)
            {
                if ok_act.is_concrete_type() {
                    crate::types::infer_generic_arguments(ok_pat, ok_act, &mut bindings)
                        .map_err(|message| CompileError::new(message, span))?;
                    child.type_bindings = bindings
                        .iter()
                        .filter(|(_, ty)| ty.is_concrete_type())
                        .map(|(name, ty)| (name.clone(), ty.clone()))
                        .collect();
                }
                if err_act.is_concrete_type()
                    && let Type::Result(_, err_pat) = child.signature_type(result)
                {
                    crate::types::infer_generic_arguments(&err_pat, err_act, &mut bindings)
                        .map_err(|message| CompileError::new(message, span))?;
                }
            } else if expected.is_concrete_type() {
                crate::types::infer_generic_arguments(&resolved_result, expected, &mut bindings)
                    .map_err(|message| CompileError::new(message, span))?;
            }
        }
        self.finish_instantiation(function, declaration, child, bindings, span)
    }

    pub(super) fn instantiate_with_types(
        &self,
        function: FunctionId,
        types: &[Type],
        span: Span,
    ) -> Result<FunctionId, CompileError> {
        let Some(declaration) = self.generated.templates.get(&function) else {
            return Ok(function);
        };
        let mut child = self.instance_lowerer();
        child.namespace = declaration
            .qualified_name
            .rsplit_once("::")
            .map_or_else(String::new, |(namespace, _)| namespace.to_owned());
        child.self_type = declaration.self_type.clone();
        child.type_bounds = declaration
            .generic_parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
            .collect();
        if let Some(required) = &declaration.trait_type {
            child
                .type_bounds
                .insert("Self".into(), vec![required.clone()]);
        }
        let bindings = declaration
            .generic_parameters
            .iter()
            .zip(types.iter())
            .map(|(parameter, ty)| (parameter.name.clone(), ty.clone()))
            .collect();
        self.finish_instantiation(function, declaration, child, bindings, span)
    }

    fn finish_instantiation(
        &self,
        function: FunctionId,
        declaration: &FunctionDeclaration<'a>,
        mut child: FunctionLowerer<'a>,
        mut bindings: HashMap<String, Type>,
        span: Span,
    ) -> Result<FunctionId, CompileError> {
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
        for _ in 0..=declaration.generic_parameters.len() {
            let mut changed = false;
            child.type_bindings = bindings
                .iter()
                .filter(|(_, ty)| ty.is_concrete_type())
                .map(|(name, ty)| (name.clone(), ty.clone()))
                .collect();
            for parameter in &declaration.generic_parameters {
                let Some(actual) = bindings
                    .get(&parameter.name)
                    .filter(|ty| ty.is_concrete_type())
                    .cloned()
                else {
                    continue;
                };
                for bound in &parameter.bounds {
                    let resolved = self
                        .declaration_types
                        .resolve_canonical(&child.signature_type(bound));
                    let Type::ConstrainedTrait {
                        name,
                        arguments,
                        bindings: assoc_bindings,
                    } = resolved
                    else {
                        continue;
                    };
                    for (assoc, expected_ty) in assoc_bindings {
                        let projected =
                            self.declaration_types.resolve_canonical(&Type::Associated {
                                base: Box::new(actual.clone()),
                                trait_name: Some(name.clone()),
                                trait_arguments: arguments.clone(),
                                name: assoc,
                                arguments: Vec::new(),
                            });
                        if projected.is_concrete_type() {
                            let before = bindings.clone();
                            crate::types::infer_generic_arguments(
                                &expected_ty,
                                &projected,
                                &mut bindings,
                            )
                            .map_err(|message| CompileError::new(message, span))?;
                            if bindings != before {
                                changed = true;
                            }
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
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
                    let required = self
                        .declaration_types
                        .resolve_canonical(&child.signature_type(bound).substitute(&bindings));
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
                        // Capture capability is checked at the source value and
                        // again at the typed callable parameter boundary in VM.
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
        if let (Some(owner), Some(required)) = (&declaration.self_type, &declaration.trait_type) {
            self.remember_trait_instance(
                &child.signature_type(owner).substitute(&bindings),
                &child.signature_type(required).substitute(&bindings),
            );
        }
        let key = (function, types.clone());
        if let Some(instance) = self.generated.instances.borrow().get(&key) {
            return Ok(*instance);
        }
        if let Some(body) = declaration
            .source_method
            .as_ref()
            .and_then(|method| self.def_map.method_resolution(method))
            .or_else(|| self.def_map.resolution(declaration.name_span))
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
        lowered.name = if types.is_empty() {
            declaration.qualified_name.clone()
        } else {
            format!(
                "{}::<{}>",
                declaration.qualified_name,
                types
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        lowered.exported = false;
        self.generated
            .functions
            .borrow_mut()
            .push((instance, lowered));
        Ok(instance)
    }

    pub(super) fn direct_function_call(
        &mut self,
        function: FunctionId,
        call: &'a Expr,
        callee: &'a Expr,
        arguments: &'a [Expr],
    ) -> Result<HirExpression, CompileError> {
        let types = arguments
            .iter()
            .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown))
            .collect::<Vec<_>>();
        let expected = self.expression_type(call);
        let owner = self.call_owner(function, callee);
        let explicit = match callee {
            Expr::GenericPath { arguments, .. } => arguments.as_slice(),
            _ => &[],
        };
        let function = self.instantiate_with_owner(
            function,
            &types,
            expected.as_ref(),
            explicit,
            owner.as_ref(),
            call.span(),
        )?;
        Ok(HirExpression::Call {
            function,
            arguments: arguments
                .iter()
                .map(|argument| self.expression(argument))
                .collect::<Result<_, _>>()?,
            span: call.span(),
        })
    }

    pub(super) fn function_value(
        &self,
        function: FunctionId,
        expression: &Expr,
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
        let owner = self.call_owner(function, expression);
        let explicit = match expression {
            Expr::GenericPath { arguments, .. } => arguments.as_slice(),
            _ => &[],
        };
        let function = self.instantiate_with_owner(
            function,
            arguments,
            expected,
            explicit,
            owner.as_ref(),
            expression.span(),
        )?;
        Ok(HirExpression::Function {
            function,
            span: expression.span(),
        })
    }

    fn call_owner(&self, function: FunctionId, expression: &Expr) -> Option<Type> {
        self.generated
            .templates
            .get(&function)?
            .self_type
            .as_ref()?;
        match expression {
            Expr::QualifiedPath { target, .. } => Some(self.signature_type(target)),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                let (_, owner) = segments.split_last()?;
                let arguments = match expression {
                    Expr::GenericPath {
                        owner_arguments, ..
                    } => owner_arguments.clone(),
                    _ => Vec::new(),
                };
                let raw = Type::Named {
                    name: owner.join("::"),
                    arguments,
                };
                let ty = if owner == ["Self"] {
                    self.signature_type(&raw)
                } else {
                    self.associated_owner_type(&raw)
                };
                // An unparameterized owner is an inference request, not a zero-arity instance.
                match &ty {
                    Type::Named { arguments, .. }
                        if arguments.is_empty()
                            && self.generated.templates[&function].owner_parameter_count > 0 =>
                    {
                        None
                    }
                    _ => Some(ty),
                }
            }
            _ => None,
        }
    }
}
