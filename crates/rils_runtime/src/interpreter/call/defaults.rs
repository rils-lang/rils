//! Structural default construction delegates declared leaves to their trait implementation.

use super::*;

impl Interpreter {
    pub(super) fn default_value(
        &mut self,
        ty: &Type,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let context =
            crate::runtime_builtins::NativeOwnedContext::from_environment(&environment.borrow());
        materialize_default(ty, &context, span, &mut |ty| {
            let missing =
                || RuntimeError::new(format!("type `{ty}` does not implement Default"), span);
            let function = if let Type::Named { name, .. } = ty {
                match environment.borrow().get_declaration(name) {
                    Some(crate::value::Declaration::StructType(definition)) => definition
                        .trait_methods
                        .borrow()
                        .get("Default")
                        .and_then(|methods| methods.get("default"))
                        .cloned(),
                    Some(crate::value::Declaration::EnumType(definition)) => definition
                        .trait_methods
                        .borrow()
                        .get("Default")
                        .and_then(|methods| methods.get("default"))
                        .cloned(),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(function) = function {
                return self.call_owned_with_type(
                    Value::from_callable(function),
                    Vec::new(),
                    span,
                    environment.clone(),
                    Some(ty),
                );
            }
            if let Type::Named { name, .. } = ty {
                match environment.borrow().get_declaration(name) {
                    Some(crate::value::Declaration::StructType(definition))
                        if !definition.opaque_native =>
                    {
                        return Err(missing());
                    }
                    Some(crate::value::Declaration::EnumType(_)) => return Err(missing()),
                    _ => {}
                }
            }
            if let Some(symbol) = rils_frontend::standard_library::builtin_trait_member_for_type(
                ty, "Default", "default",
            )
            .and_then(|member| member.native_symbol)
            {
                return self.call_native_owned_symbol(
                    symbol,
                    Vec::new(),
                    Some(ty),
                    span,
                    environment.clone(),
                );
            }
            Err(missing())
        })
    }
}

fn materialize_default(
    ty: &Type,
    context: &crate::runtime_builtins::NativeOwnedContext,
    span: Span,
    trait_call: &mut dyn FnMut(&Type) -> Result<Value, RuntimeError>,
) -> Result<Value, RuntimeError> {
    use rils_frontend::default::DefaultPlan;

    fn materialize(
        plan: &DefaultPlan,
        ty: &Type,
        context: &crate::runtime_builtins::NativeOwnedContext,
        span: Span,
        trait_call: &mut dyn FnMut(&Type) -> Result<Value, RuntimeError>,
    ) -> Result<Value, RuntimeError> {
        let bridge = |message| RuntimeError::new(message, span);
        Ok(match plan {
            DefaultPlan::Tuple(elements) => {
                let mut values = Vec::with_capacity(elements.len());
                let Type::Tuple(types) = ty else {
                    return Err(bridge("invalid tuple default type".into()));
                };
                for (element, field_type) in elements.iter().zip(types) {
                    let value = materialize(element, field_type, context, span, trait_call)?;
                    values.push(value);
                }
                context
                    .storage()
                    .construct_tuple(ty, values)
                    .map_err(bridge)?
            }
            DefaultPlan::Array {
                element,
                element_type,
                length,
            } => {
                let mut values = Vec::with_capacity(*length);
                for _ in 0..*length {
                    let value = materialize(element, element_type, context, span, trait_call)?;
                    values.push(value);
                }
                context
                    .storage()
                    .construct_array(ty, values)
                    .map_err(bridge)?
            }
            DefaultPlan::TraitCall(ty) => return trait_call(ty),
        })
    }
    let Some(plan) = rils_frontend::default::default_plan(ty) else {
        return Err(RuntimeError::new(
            format!("type `{ty}` does not implement Default"),
            span,
        ));
    };
    materialize(&plan, ty, context, span, trait_call)
}
