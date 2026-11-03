//! Unary operators invoke the declared consuming trait method.
use super::*;

impl VirtualMachine<'_> {
    pub(super) fn unary_value(
        &mut self,
        operator: UnaryOp,
        value: Value,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let (trait_name, method) = rils_builtins::unary_operator_contract(operator)
            .ok_or_else(|| BytecodeError::new("dereference requires a place instruction", span))?;
        self.invoke_owned_trait(value, &Type::named(trait_name), method, vec![], span)?
            .ok_or_else(|| {
                BytecodeError::new(format!("no applicable `{trait_name}` implementation"), span)
            })
    }
}
