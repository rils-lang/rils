//! Lower structural defaults and ordinary declared Default calls.

use super::*;

impl FunctionLowerer<'_> {
    fn default_trait_call(&self, ty: &Type, span: Span) -> Result<HirExpression, CompileError> {
        if let Type::Named { name, .. } = ty
            && let Some(callable) =
                self.trait_callables
                    .get(&(name.clone(), "Default".into(), "default".into()))
        {
            return Ok(HirExpression::ApplyStorage {
                value: Box::new(HirExpression::Call {
                    function: self.instantiate_with_owner(
                        callable.function,
                        &[],
                        Some(ty),
                        &[],
                        Some(ty),
                        span,
                    )?,
                    arguments: Vec::new(),
                    span,
                }),
                expected: ty.clone(),
                span,
            });
        }
        if !matches!(ty, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
            && let Some(symbol) = rils_frontend::standard_library::builtin_trait_member_for_type(
                ty, "Default", "default",
            )
            .and_then(|member| member.native_symbol)
        {
            return Ok(HirExpression::CallNative {
                symbol: symbol.into(),
                return_type: Some(ty.clone()),
                arguments: Vec::new(),
                span,
            });
        }
        Err(CompileError::unsupported(
            format!("type `{ty}` does not implement Default"),
            span,
        ))
    }

    pub(super) fn default_expression(
        &self,
        ty: &Type,
        span: Span,
    ) -> Result<HirExpression, CompileError> {
        use rils_frontend::default::DefaultPlan;

        let Some(plan) = rils_frontend::default::default_plan(ty) else {
            return Err(CompileError::unsupported(
                format!("type `{ty}` does not implement Default"),
                span,
            ));
        };
        fn lower(
            lowerer: &FunctionLowerer<'_>,
            plan: &DefaultPlan,
            ty: &Type,
            span: Span,
        ) -> Result<HirExpression, CompileError> {
            Ok(match plan {
                DefaultPlan::Tuple(elements) => {
                    let Type::Tuple(types) = ty else {
                        return Err(CompileError::new("invalid tuple default type", span));
                    };
                    HirExpression::Tuple {
                        expected: ty.clone(),
                        elements: elements
                            .iter()
                            .zip(types)
                            .map(|(element, field_type)| lower(lowerer, element, field_type, span))
                            .collect::<Result<_, _>>()?,
                        span,
                    }
                }
                DefaultPlan::Array {
                    element,
                    element_type,
                    length,
                } => HirExpression::Array {
                    expected: ty.clone(),
                    elements: (0..*length)
                        .map(|_| lower(lowerer, element, element_type, span))
                        .collect::<Result<_, _>>()?,
                    repeat: None,
                    span,
                },
                DefaultPlan::TraitCall(ty) => return lowerer.default_trait_call(ty, span),
            })
        }
        lower(self, &plan, ty, span)
    }
}
