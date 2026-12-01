use super::*;

impl Interpreter {
    pub(super) fn borrowed_operand(
        &mut self,
        expression: &Expr,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        fn is_place(expression: &Expr, environment: &EnvironmentRef) -> bool {
            match expression {
                Expr::Variable { name, .. } => name != "None",
                Expr::Path { segments, .. } => environment
                    .borrow()
                    .data_owner(&segments.join("::"))
                    .is_some(),
                Expr::Member { object, .. } | Expr::Index { object, .. } => {
                    is_place(object, environment)
                }
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    ..
                } => true,
                _ => false,
            }
        }
        if is_place(expression, &environment) {
            self.resolve_place(expression, &environment, expression.span())?
                .borrow(false, expression.span())
        } else {
            self.evaluate(expression, environment)
        }
    }
    pub(super) fn unary(
        &mut self,
        operator: UnaryOp,
        value: Value,
        span: Span,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let (trait_name, method) = rils_builtins::unary_operator_contract(operator)
            .expect("dereference is handled during evaluation");
        self.invoke_owned_trait(
            value,
            &Type::named(trait_name),
            method,
            vec![],
            span,
            environment,
        )?
        .ok_or_else(|| {
            RuntimeError::new(format!("no applicable `{trait_name}` implementation"), span)
        })
    }

    pub(super) fn binary(
        &self,
        left: Value,
        operator: BinaryOp,
        right: Value,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        crate::numeric::binary(left, operator, right)
            .map_err(|message| RuntimeError::new(message, span))
    }
}
