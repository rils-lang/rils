//! Apply the frontend's contextual signature to a generic function value.
use super::super::*;

impl Interpreter {
    pub(super) fn contextual_callable(
        &self,
        value: Value,
        expression: &Expr,
        environment: &EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let Some(function) = value.as_callable::<UserFunction>() else {
            return Ok(value);
        };
        if function.generic_parameters.is_empty() || function.owner_type.is_some() {
            return Ok(value);
        }
        let Some(inferred @ Type::Function { .. }) = self
            .semantic_expression_ids
            .as_ref()
            .and_then(|ids| ids.get(expression))
            .and_then(|id| self.typeck_results.as_ref()?.expression_type(id))
        else {
            return Ok(value);
        };
        let expected = expand_resolved_type(
            &inferred.substitute(&environment.borrow().type_bindings()),
            environment,
            expression.span(),
        )?;
        if !expected.is_concrete_type() {
            return Ok(value);
        }
        let signature = crate::value::callable::CallTarget::signature(function.as_ref())
            .expect("script function signature");
        let mut bindings = HashMap::new();
        if let (
            Type::Function {
                parameters: Some(parameters),
                ..
            },
            Type::Function {
                parameters: Some(actual),
                ..
            },
        ) = (&signature, &expected)
        {
            for (parameter, actual) in parameters.iter().zip(actual) {
                infer_type_from_type(parameter, actual, &mut bindings)
                    .map_err(|message| RuntimeError::new(message, expression.span()))?;
            }
        }
        let signature = expand_resolved_type(
            &signature.substitute(&bindings),
            &function.closure,
            expression.span(),
        )?;
        infer_type_from_type(&signature, &expected, &mut bindings)
            .map_err(|message| RuntimeError::new(message, expression.span()))?;
        let explicit = function
            .generic_parameters
            .iter()
            .map(|parameter| {
                bindings
                    .get(&parameter.name)
                    .filter(|ty| ty.is_concrete_type())
                    .cloned()
            })
            .collect::<Option<Vec<_>>>();
        let Some(explicit) = explicit else {
            return Ok(value);
        };
        self.specialize_user_function(function, &explicit, environment, expression.span())
    }
}
