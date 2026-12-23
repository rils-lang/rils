//! Instantiate declaration-owned implementation bodies for dynamic trait calls.

use super::*;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn builtin_impl_value(
        &mut self,
        expression: &'a Expr,
    ) -> Result<Option<HirExpression>, CompileError> {
        let Some(Type::Function {
            parameters: Some(parameters),
            return_type,
        }) = self.expression_type(expression)
        else {
            return Ok(None);
        };
        let (target, required, member, object) = match expression {
            Expr::Member { object, name, .. } => {
                let Some(target) = self.expression_type(object) else {
                    return Ok(None);
                };
                if self.declaration_types.has_field(&target, name) {
                    return Ok(None);
                }
                (target, None, name.as_str(), Some(object.as_ref()))
            }
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                member,
                ..
            } => (
                self.signature_type(target),
                Some(self.signature_type(&Type::Named {
                    name: trait_name.clone(),
                    arguments: trait_arguments.clone(),
                })),
                member.as_str(),
                None,
            ),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                let Some((member, owner)) = segments.split_last() else {
                    return Ok(None);
                };
                let owner = self.signature_type(&Type::Named {
                    name: owner.join("::"),
                    arguments: match expression {
                        Expr::GenericPath {
                            owner_arguments, ..
                        } => owner_arguments.clone(),
                        _ => Vec::new(),
                    },
                });
                if let Type::Named { name, .. } = &owner
                    && !self.declaration_types.is_declared_type(name)
                    && rils_frontend::standard_library::builtin_trait_name(name).is_some()
                {
                    let Some(target) = parameters.first() else {
                        return Ok(None);
                    };
                    (target.clone(), Some(owner), member.as_str(), None)
                } else {
                    (owner, None, member.as_str(), None)
                }
            }
            _ => return Ok(None),
        };
        let Some((implementation, receiver)) = self
            .declaration_types
            .builtin_impl_method(&target, required.as_ref(), member)
            .or_else(|| {
                let candidates = if object.is_some() {
                    self.declaration_types
                        .member_call_candidates_with_result(
                            &target,
                            member,
                            &parameters,
                            Some(&return_type),
                        )
                        .into_iter()
                        .map(|(trait_ty, _)| (target.clone(), trait_ty))
                        .collect::<Vec<_>>()
                } else {
                    self.declaration_types
                        .associated_trait_call_candidates(
                            &target,
                            member,
                            &parameters,
                            Some(&return_type),
                        )
                        .into_iter()
                        .map(|(resolved_target, trait_ty, _)| (resolved_target, trait_ty))
                        .collect::<Vec<_>>()
                };
                if let [(resolved_target, trait_ty)] = candidates.as_slice() {
                    self.declaration_types.builtin_impl_method(
                        resolved_target,
                        Some(trait_ty),
                        member,
                    )
                } else {
                    None
                }
            })
        else {
            return Ok(None);
        };
        let name = rils_frontend::builtin_impl_function_name(implementation, member);
        let Some(function) = self.symbol_id(self.functions, &name) else {
            return Err(CompileError::new(
                format!("exported implementation `{name}` has no compiled body"),
                expression.span(),
            ));
        };
        let mut actual = parameters;
        let receiver = receiver.map(|receiver| match receiver {
            rils_builtins::ReceiverMode::Owned => ReceiverMode::Owned,
            rils_builtins::ReceiverMode::Shared => ReceiverMode::Reference { mutable: false },
            rils_builtins::ReceiverMode::Mutable => ReceiverMode::Reference { mutable: true },
        });
        if object.is_some()
            && let Some(receiver) = receiver
        {
            actual.insert(
                0,
                match receiver {
                    ReceiverMode::Owned => target,
                    ReceiverMode::Reference { mutable } => Type::Reference {
                        mutable,
                        inner: Box::new(target),
                    },
                },
            );
        }
        let explicit = match expression {
            Expr::Member { arguments, .. } | Expr::GenericPath { arguments, .. } => {
                arguments.as_slice()
            }
            _ => &[],
        };
        let function = self.instantiate_function(
            function,
            &actual,
            Some(&return_type),
            explicit,
            expression.span(),
        )?;
        Ok(Some(
            if let (Some(object), Some(receiver)) = (object, receiver) {
                HirExpression::BindMethod {
                    function,
                    receiver: Box::new(self.method_receiver(object, receiver)?),
                    span: expression.span(),
                }
            } else {
                HirExpression::Function {
                    function,
                    span: expression.span(),
                }
            },
        ))
    }

    pub(super) fn instantiate_builtin_impls(
        &self,
        target: &Type,
        iterators: &mut HashMap<String, HirIteratorMethods>,
        implementations: &mut Vec<HirTraitImplementation>,
    ) -> Result<(), CompileError> {
        for declaration in rils_frontend::builtin_impls() {
            let Some(impl_trait) = &declaration.trait_type else {
                continue;
            };
            let mut bindings = HashMap::new();
            let declared_target = self
                .declaration_types
                .resolve(&declaration.target, &declaration.module);
            if crate::types::infer_generic_arguments(&declared_target, target, &mut bindings)
                .is_err()
            {
                continue;
            }
            let required = self
                .declaration_types
                .resolve(impl_trait, &declaration.module)
                .substitute(&bindings);
            if !required.is_concrete_type() {
                continue;
            }
            let builtin_trait = match &required {
                Type::Named { name, .. } => {
                    rils_frontend::standard_library::builtin_trait_name(name)
                }
                _ => None,
            };
            if matches!(
                builtin_trait,
                Some(
                    "From"
                        | "Into"
                        | "TryFrom"
                        | "TryInto"
                        | "FromIterator"
                        | "Extend"
                        | "Sum"
                        | "FromStr"
                )
            ) {
                continue;
            }
            if implementations.iter().any(|entry| {
                entry.target == target.to_string() && entry.trait_name == required.to_string()
            }) {
                continue;
            }
            let mut methods = HashMap::new();
            let mut source = SourceId::UNKNOWN;
            for method in &declaration.methods {
                if !method.generic_parameters.is_empty()
                    || !self
                        .declaration_types
                        .builtin_impl_method(target, Some(&required), &method.name)
                        .is_some_and(|(id, _)| id == declaration.id)
                {
                    continue;
                }
                let Some(specialized) = rils_frontend::specialize_builtin_impl(
                    declaration.id,
                    target,
                    Some(&required),
                    &method.name,
                ) else {
                    continue;
                };
                let name = rils_frontend::builtin_impl_function_name(declaration.id, &method.name);
                let function = self.symbol_id(self.functions, &name).ok_or_else(|| {
                    CompileError::new(
                        format!("exported implementation `{name}` has no compiled body"),
                        method.span,
                    )
                })?;
                let arguments = specialized
                    .parameters
                    .iter()
                    .map(|parameter| {
                        parameter
                            .type_annotation
                            .as_ref()
                            .map(|ty| self.declaration_types.resolve(ty, &declaration.module))
                            .unwrap_or_else(|| target.clone())
                    })
                    .collect::<Vec<_>>();
                let expected = specialized
                    .return_type
                    .as_ref()
                    .map(|ty| self.declaration_types.resolve(ty, &declaration.module));
                let span = self
                    .generated
                    .templates
                    .get(&function)
                    .map_or(method.span, |template| template.name_span);
                let function =
                    self.instantiate_function(function, &arguments, expected.as_ref(), &[], span)?;
                source = span.source;
                methods.insert(method.name.clone(), function);
                let trait_name = match &required {
                    Type::Named { name, .. } => {
                        rils_frontend::standard_library::builtin_trait_name(name)
                    }
                    _ => None,
                };
                match (trait_name, method.name.as_str()) {
                    (Some("Iterator"), "next") => {
                        iterators.entry(target.to_string()).or_default().next = Some(function)
                    }
                    (Some("IntoIterator"), "into_iter") => {
                        iterators.entry(target.to_string()).or_default().into_iter = Some(function)
                    }
                    _ => {}
                }
            }
            if !methods.is_empty() {
                implementations.push(HirTraitImplementation {
                    source,
                    target: target.to_string(),
                    trait_name: required.to_string(),
                    methods,
                    generic_methods: Vec::new(),
                });
            }
        }
        Ok(())
    }
}
