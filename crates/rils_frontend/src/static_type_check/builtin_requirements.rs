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
                    Expr::GenericPath { arguments, .. } => arguments.clone(),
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
        if matches!(&target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
        {
            return;
        }
        let Some(member) = crate::standard_library::builtin_member_for_type(&target, name) else {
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
