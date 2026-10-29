//! Generic calls retain their declaring trait after substituting the receiver.
use super::super::*;

impl Interpreter {
    pub(super) fn evaluate_bound_member(
        &mut self,
        object: &Expr,
        member: &str,
        span: Span,
        environment: &EnvironmentRef,
    ) -> Result<Option<Value>, RuntimeError> {
        let Some(mut raw) = self
            .semantic_expression_ids
            .as_ref()
            .and_then(|ids| ids.get(object))
            .and_then(|id| self.typeck_results.as_ref()?.expression_type(id))
        else {
            return Ok(None);
        };
        let borrowed = matches!(raw, Type::Reference { .. });
        while let Type::Reference { inner, .. } = raw {
            raw = inner;
        }
        let candidates = environment.borrow().generic_member_candidates(raw, member);
        let [(required @ Type::Named { name: owner, .. }, signature)] = candidates.as_slice()
        else {
            return Ok(None);
        };
        if !environment
            .borrow()
            .declaration_types()
            .is_declared_type(owner)
        {
            return Ok(None);
        }
        let Type::Function {
            parameters: Some(parameters),
            ..
        } = signature
        else {
            return Ok(None);
        };
        let receiver = match parameters.first() {
            Some(Type::Reference { .. }) if borrowed => {
                self.evaluate(object, environment.clone())?
            }
            Some(Type::Reference { mutable, .. }) => self
                .resolve_place(object, environment, span)?
                .borrow(*mutable, span)?,
            _ => self.evaluate(object, environment.clone())?,
        };
        let definition = rils_execution::value::native_instance::value_definition(&receiver)
            .map_err(|message| RuntimeError::new(message, span))?;
        let key = rils_execution::runtime_type::receiver_type(&receiver)
            .and_then(|target| {
                environment
                    .borrow()
                    .declaration_types()
                    .trait_implementation_template(&target, required)
            })
            .unwrap_or_else(|| required.clone())
            .to_string();
        let function = match definition {
            Some(crate::value::Declaration::StructType(definition)) => definition
                .trait_methods
                .borrow()
                .get(&key)
                .and_then(|methods| methods.get(member))
                .cloned(),
            Some(crate::value::Declaration::EnumType(definition)) => definition
                .trait_methods
                .borrow()
                .get(&key)
                .and_then(|methods| methods.get(member))
                .cloned(),
            _ => None,
        }
        .ok_or_else(|| {
            RuntimeError::new(format!("no implementation for `{owner}::{member}`"), span)
        })?;
        Ok(Some(Value::from_callable(Rc::new(BoundMethod {
            receiver: Rc::new(receiver),
            function,
        }))))
    }
}
