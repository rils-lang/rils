//! Dispatch partial ordering through the standard-library comparison contract.
use super::*;

impl VirtualMachine<'_> {
    pub(super) fn binary_value(
        &mut self,
        left: Value,
        operator: BinaryOp,
        right: Value,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let numeric = Type::of_value(&left).is_some_and(|ty| ty.is_numeric());
        if !numeric
            && Type::of_value(&left) != Some(Type::String)
            && let Some((trait_name, method)) = rils_builtins::binary_operator_contract(operator)
            && let Some(rhs) = Type::of_value(&right)
        {
            let trait_instance = Type::Named {
                name: trait_name.into(),
                arguments: vec![rhs],
            }
            .to_string();
            return self
                .invoke_owned_trait(left, &trait_instance, method, vec![right], span)?
                .ok_or_else(|| {
                    BytecodeError::new(
                        format!("no applicable `{trait_instance}` implementation"),
                        span,
                    )
                });
        }
        if !numeric && matches!(operator, BinaryOp::Equal | BinaryOp::NotEqual) {
            let declarations = self.native_context.clone();
            let result = crate::runtime_builtins::test_partial_equal(
                &left,
                &right,
                operator == BinaryOp::NotEqual,
                &declarations,
                &mut |receiver, trait_name, method, arguments| {
                    self.invoke_context_trait(receiver, trait_name, method, arguments, span)
                },
            )
            .map_err(|error| match error {
                crate::runtime_builtins::NativeCallError::Bridge(message) => {
                    BytecodeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            })?;
            return Ok(Value::from(rils_execution::value::native_bool(result)));
        }
        if numeric
            || !matches!(
                operator,
                BinaryOp::Less | BinaryOp::LessEqual | BinaryOp::Greater | BinaryOp::GreaterEqual
            )
        {
            return binary(left, operator, right, span);
        }
        let declarations = self.native_context.clone();
        let result = crate::runtime_builtins::test_partial_order(
            &left,
            operator,
            &right,
            &declarations,
            &mut |receiver, trait_name, method, arguments| {
                self.invoke_context_trait(receiver, trait_name, method, arguments, span)
            },
        )
        .map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                BytecodeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })?;
        Ok(Value::from(rils_execution::value::native_bool(result)))
    }
}
