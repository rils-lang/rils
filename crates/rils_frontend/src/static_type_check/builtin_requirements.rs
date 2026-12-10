//! Enforce declaration-owned method bounds for calls and first-class methods.
use super::*;

impl Checker<'_> {
    pub(super) fn check_builtin_requirements(
        &mut self,
        expression: &Expr,
        call: Option<(&[Expr], Type)>,
    ) {
        let (target, name, bound_receiver) = match expression {
            Expr::Member { object, name, .. } => (self.ty(object), name, true),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                if self.value_bindings.contains(&expression.span()) {
                    return;
                }
                let Some((name, owner)) =
                    segments.split_last().filter(|(_, owner)| !owner.is_empty())
                else {
                    return;
                };
                let arguments = match expression {
                    Expr::GenericPath {
                        owner_arguments, ..
                    } => owner_arguments.clone(),
                    _ => Vec::new(),
                };
                (
                    Type::Named {
                        name: owner.join("::"),
                        arguments,
                    },
                    name,
                    false,
                )
            }
            _ => return,
        };
        let mut target = if bound_receiver {
            self.declaration_types.resolve_canonical(&target)
        } else {
            self.declaration_types
                .associated_owner(&target, &self.module_path)
        };
        while let Type::Reference { inner, .. } = target {
            target = *inner;
        }
        if bound_receiver
            && !expression.span().source.is_generated()
            && !self.derived_origins.contains(&expression.span())
            && matches!(
                name.as_str(),
                "min" | "max" | "flatten" | "copied" | "cloned"
            )
        {
            let assumptions = self
                .generic_bounds
                .iter()
                .map(|(name, bounds)| {
                    (
                        name.clone(),
                        Type::BoundVariable {
                            name: name.clone(),
                            bounds: bounds.iter().map(|bound| self.syntax_type(bound)).collect(),
                        },
                    )
                })
                .collect();
            let check_target = target.substitute(&assumptions);
            if self
                .declaration_types
                .implements_trait(&check_target, "core::iter::Iterator")
                && !self
                    .declaration_types
                    .has_inherent_method(&check_target, name)
                && let Some(message) = crate::standard_library::iterator_native_method_error(
                    &self.declaration_types,
                    &check_target,
                    name,
                )
                && !self.generic_type_diagnostics.iter().any(|diagnostic| {
                    diagnostic.span == expression.span() && diagnostic.message == message
                })
            {
                self.generic_type_diagnostics
                    .push(AnalysisDiagnostic::error(
                        message.clone(),
                        expression.span(),
                    ));
                self.diagnostic(message, expression.span());
            }
        }
        if matches!(&target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
        {
            return;
        }
        if let Type::Named { name, .. } = &target
            && let Some(owner) = rils_builtins::builtin(name)
            && !owner.native_instances.is_empty()
        {
            let instance = call.as_ref().map(|(_, result)| self.declaration_types.resolve_canonical(result))
                .filter(|result| matches!(result, Type::Named { name: result_name, .. } if result_name == name))
                .unwrap_or_else(|| target.clone());
            if instance.is_concrete_type()
                && matches!(&instance, Type::Named { arguments, .. } if arguments.len() == owner.type_parameters.len())
                && !crate::standard_library::builtin_instance_supported(owner, &instance)
            {
                self.diagnostic(
                    format!("unsupported declared native instance `{instance}`"),
                    expression.span(),
                );
                return;
            }
        }
        if !bound_receiver
            && let Type::Named {
                name: trait_name,
                arguments: trait_args,
            } = &target
            && let Some(canonical_trait) = crate::standard_library::builtin_trait_name(trait_name)
            && let Some(owner) = rils_builtins::builtin(canonical_trait)
            && let Some(member) = owner.member(name)
            && let Some(receiver_mode) = member.receiver
            && let Some((arguments, _)) = &call
            && let Some(first_arg) = arguments.first()
        {
            let assumptions = self
                .generic_bounds
                .iter()
                .map(|(name, bounds)| {
                    (
                        name.clone(),
                        Type::BoundVariable {
                            name: name.clone(),
                            bounds: bounds.iter().map(|bound| self.syntax_type(bound)).collect(),
                        },
                    )
                })
                .collect();
            let raw_arg = self
                .declaration_types
                .resolve_canonical(&self.ty(first_arg))
                .substitute(&assumptions);
            let receiver_self = match (receiver_mode, raw_arg) {
                (
                    rils_builtins::ReceiverMode::Shared | rils_builtins::ReceiverMode::Mutable,
                    Type::Reference { inner, .. },
                ) => *inner,
                (_, other) => other,
            };
            if !expression.span().source.is_generated()
                && !self.derived_origins.contains(&expression.span())
                && receiver_self != Type::Unknown
                && (receiver_self.is_concrete_type()
                    || matches!(&receiver_self, Type::BoundVariable { name, .. } if !name.starts_with('@')))
            {
                if canonical_trait == "Clone"
                    && name == "clone"
                    && crate::ownership::clone_carries_mutable_reference(
                        &self.declaration_types,
                        &self.module_path,
                        &receiver_self,
                    )
                {
                    // Ownership reference-permission analysis reports the more
                    // specific shared-clone mutable-reference diagnostic.
                    return;
                }
                let required = Type::Named {
                    name: owner.path.into(),
                    arguments: trait_args.clone(),
                };
                let required = self
                    .declaration_types
                    .trait_instance(&receiver_self, &required)
                    .unwrap_or(required);
                if required.is_concrete_type()
                    && self
                        .declaration_types
                        .trait_obligation(&receiver_self, &required)
                        == crate::semantic::TraitObligation::Unsatisfied
                {
                    let message = format!(
                        "type `{receiver_self}` does not implement required trait `{required}` for method `{name}`"
                    );
                    if !self.generic_type_diagnostics.iter().any(|diagnostic| {
                        diagnostic.span == expression.span() && diagnostic.message == message
                    }) {
                        self.generic_type_diagnostics
                            .push(AnalysisDiagnostic::error(
                                message.clone(),
                                expression.span(),
                            ));
                        self.diagnostic(message, expression.span());
                    }
                } else if canonical_trait == "Iterator"
                    && let Some(message) = crate::standard_library::iterator_native_method_error(
                        &self.declaration_types,
                        &receiver_self,
                        name,
                    )
                    && !self.generic_type_diagnostics.iter().any(|diagnostic| {
                        diagnostic.span == expression.span() && diagnostic.message == message
                    })
                {
                    self.generic_type_diagnostics
                        .push(AnalysisDiagnostic::error(
                            message.clone(),
                            expression.span(),
                        ));
                    self.diagnostic(message, expression.span());
                }
            }
            return;
        }
        let Some(member) = crate::standard_library::builtin_member_for_type(&target, name) else {
            let assumptions = self
                .generic_bounds
                .iter()
                .map(|(name, bounds)| {
                    (
                        name.clone(),
                        Type::BoundVariable {
                            name: name.clone(),
                            bounds: bounds.iter().map(|bound| self.syntax_type(bound)).collect(),
                        },
                    )
                })
                .collect();
            let check_target = if bound_receiver {
                target.substitute(&assumptions)
            } else if let Some((arguments, _)) = &call
                && let Some(first_arg) = arguments.first()
            {
                let raw = self
                    .declaration_types
                    .resolve_canonical(&self.ty(first_arg))
                    .substitute(&assumptions);
                match raw {
                    Type::Reference { inner, .. } => *inner,
                    other => other,
                }
            } else {
                target.substitute(&assumptions)
            };
            for (actual, required) in self
                .declaration_types
                .builtin_inherent_missing_bounds(&check_target, name)
            {
                let message = format!(
                    "type `{actual}` does not implement required trait `{required}` for method `{name}`"
                );
                if self.generic_type_diagnostics.iter().any(|diagnostic| {
                    diagnostic.span == expression.span() && diagnostic.message == message
                }) {
                    continue;
                }
                self.generic_type_diagnostics
                    .push(AnalysisDiagnostic::error(
                        message.clone(),
                        expression.span(),
                    ));
                self.diagnostic(message, expression.span());
            }
            return;
        };
        let signature = match call {
            Some((arguments, result)) => Type::function(
                arguments
                    .iter()
                    .map(|argument| self.declaration_types.resolve_canonical(&self.ty(argument)))
                    .collect(),
                self.declaration_types.resolve_canonical(&result),
            ),
            None => self
                .declaration_types
                .resolve_canonical(&self.ty(expression)),
        };
        for (actual, required) in crate::standard_library::builtin_method_requirements(
            &target,
            member,
            &signature,
            bound_receiver,
        ) {
            let assumptions = self
                .generic_bounds
                .iter()
                .map(|(name, bounds)| {
                    (
                        name.clone(),
                        Type::BoundVariable {
                            name: name.clone(),
                            bounds: bounds.iter().map(|bound| self.syntax_type(bound)).collect(),
                        },
                    )
                })
                .collect();
            let actual = self
                .declaration_types
                .resolve_canonical(&actual)
                .substitute(&assumptions);
            if actual == Type::Unknown {
                continue;
            }
            if self.declaration_types.trait_obligation(&actual, &required)
                != crate::semantic::TraitObligation::Satisfied
            {
                let message = format!(
                    "type `{actual}` does not implement required trait `{required}` for method `{name}`"
                );
                if self.generic_type_diagnostics.iter().any(|diagnostic| {
                    diagnostic.span == expression.span() && diagnostic.message == message
                }) {
                    continue;
                }
                self.generic_type_diagnostics
                    .push(AnalysisDiagnostic::error(
                        message.clone(),
                        expression.span(),
                    ));
                self.diagnostic(message, expression.span());
            }
        }
    }
}
