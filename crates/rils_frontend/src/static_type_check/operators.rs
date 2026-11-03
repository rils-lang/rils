//! Operator obligations use the same trait declarations as explicit calls.
use super::*;

impl Checker<'_> {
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
