//! Resolve consuming operator results from their declared associated type.
use super::*;

impl Inferencer<'_> {
    pub(super) fn unary_output(&mut self, operator: UnaryOp, operand: Type) -> Type {
        let Some((trait_name, _)) = rils_builtins::unary_operator_contract(operator) else {
            return Type::Unknown;
        };
        let resolved = self.resolve_numeric_type(&operand, false);
        // Preserve unfixed literals so the surrounding annotation can still
        // select their concrete instance before trait validation.
        if matches!(
            resolved,
            Type::IntegerInference(_) | Type::FloatInference(_)
        ) {
            return operand;
        }
        let target = match &resolved {
            Type::Variable(name) => self
                .lookup(name)
                .map(|binding| binding.ty.clone())
                .unwrap_or_else(|| resolved.clone()),
            _ => resolved,
        };
        if self
            .declaration_types
            .trait_obligation(&target, &Type::named(trait_name))
            != crate::semantic::TraitObligation::Satisfied
        {
            return Type::Unknown;
        }
        self.syntax_type(&Type::Associated {
            base: Box::new(target),
            trait_name: Some(trait_name.into()),
            trait_arguments: vec![],
            name: "Output".into(),
            arguments: vec![],
        })
    }
}
