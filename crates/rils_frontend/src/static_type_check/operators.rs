//! Operator obligations use the same trait declarations as explicit calls.
use super::*;

impl Checker<'_> {
    pub(super) fn check_binary(&mut self, left: &Expr, operator: BinaryOp, right: &Expr) {
        let left_type = self.ty(left);
        let right_type = self.ty(right);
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
        let target = self
            .declaration_types
            .resolve_canonical(&left_type.substitute(&assumptions));
        let rhs = self
            .declaration_types
            .resolve_canonical(&right_type.substitute(&assumptions));
        let comparison = rils_builtins::comparison_contract(operator);
        let contract = comparison.or_else(|| rils_builtins::binary_operator_contract(operator));
        let Some((trait_name, _)) = contract else {
            return;
        };
        let effective_rhs = if operator == BinaryOp::Add
            && target == Type::String
            && matches!(
                &rhs,
                Type::Reference {
                    mutable: false,
                    inner
                } if matches!(inner.as_ref(), Type::String)
            ) {
            Type::str_ref()
        } else {
            rhs.clone()
        };
        let required = Type::Named {
            name: trait_name.into(),
            arguments: vec![effective_rhs],
        };
        let unresolved = |ty: &Type| {
            matches!(
                ty,
                Type::Unknown
                    | Type::IntegerVariable(_)
                    | Type::FloatVariable(_)
                    | Type::IntegerInference(_)
                    | Type::FloatInference(_)
            )
        };
        if unresolved(&target)
            || unresolved(&rhs)
            || self.declaration_types.trait_obligation(&target, &required)
                == crate::semantic::TraitObligation::Satisfied
        {
            return;
        }
        let is_bitwise_or_shift = matches!(
            operator,
            BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::ShiftLeft
                | BinaryOp::ShiftRight
        );
        let generic = matches!(target, Type::Variable(_) | Type::BoundVariable { .. })
            || matches!(rhs, Type::Variable(_) | Type::BoundVariable { .. });
        if comparison.is_some() || generic {
            let message = format!(
                "type `{target}` does not implement required trait `{required}` for {}",
                if comparison.is_some() {
                    "comparison"
                } else {
                    "operator"
                }
            );
            self.generic_type_diagnostics
                .push(AnalysisDiagnostic::error(message.clone(), left.span()));
            self.diagnostic(message, left.span());
        } else if is_bitwise_or_shift || !(left_type == right_type && left_type.is_numeric()) {
            self.diagnostic(
                format!("binary operator cannot combine `{left_type}` and `{right_type}`"),
                right.span(),
            );
        }
    }

    pub(super) fn check_unary(&mut self, operator: UnaryOp, operand: &Expr, span: Span) {
        let Some((trait_name, _)) = rils_builtins::unary_operator_contract(operator) else {
            return;
        };
        let ty = self.ty(operand);
        let target = match &ty {
            Type::Variable(name) => self
                .generic_bounds
                .get(name)
                .map(|bounds| Type::BoundVariable {
                    name: name.clone(),
                    bounds: bounds.iter().map(|bound| self.syntax_type(bound)).collect(),
                })
                .unwrap_or_else(|| ty.clone()),
            _ => self.declaration_types.resolve_canonical(&ty),
        };
        if !matches!(
            target,
            Type::Unknown | Type::IntegerInference(_) | Type::FloatInference(_)
        ) && self
            .declaration_types
            .trait_obligation(&target, &Type::named(trait_name))
            != crate::semantic::TraitObligation::Satisfied
        {
            let message = format!(
                "type `{target}` does not implement required trait `{trait_name}` for unary operator"
            );
            if matches!(target, Type::Variable(_) | Type::BoundVariable { .. }) {
                self.generic_type_diagnostics
                    .push(AnalysisDiagnostic::error(message.clone(), span));
            }
            self.diagnostic(message, span);
        }
    }
}
