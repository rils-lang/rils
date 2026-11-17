//! Generic calls retain their declaring trait after substituting the receiver.
use super::super::*;

impl Interpreter {
    pub(super) fn evaluate_trait_call_member(
        &mut self,
        callee: &Expr,
        arguments: &[Expr],
        environment: &EnvironmentRef,
    ) -> Result<Option<Value>, RuntimeError> {
        let Expr::Member { object, name, span } = callee else {
            return Ok(None);
        };
        let Some(mut target) = self.constructor_type(object, environment)? else {
            return Ok(None);
        };
        let borrowed = matches!(target, Type::Reference { .. });
        while let Type::Reference { inner, .. } = target {
            target = *inner;
        }
        {
            let environment = environment.borrow();
            let declarations = environment.declaration_types();
            if !matches!(&target, Type::Named { name, .. } if declarations.is_declared_type(name)) {
                return Ok(None);
            }
            let Some(candidates) = declarations.member_candidates(&target, name) else {
                return Ok(None);
            };
            if candidates
                .iter()
                .any(|(_, result)| *result == rils_frontend::semantic::TraitObligation::Satisfied)
                || candidates
                    .iter()
                    .all(|(required, _)| required.is_concrete_type())
            {
                return Ok(None);
            }
        }
        let arguments = arguments
            .iter()
            .map(|argument| self.constructor_type(argument, environment))
            .collect::<Result<Option<Vec<_>>, _>>()?;
        let Some(arguments) = arguments else {
            return Ok(None);
        };
        let candidates = environment
            .borrow()
            .declaration_types()
            .member_call_candidates(&target, name, &arguments);
        let [
            (
                required,
                Type::Function {
                    parameters: Some(parameters),
                    ..
                },
            ),
        ] = candidates.as_slice()
        else {
            if candidates.len() > 1 {
                return Err(RuntimeError::new(
                    format!(
                        "method `{name}` is ambiguous for `{target}`; use a qualified trait path"
                    ),
                    *span,
                ));
            }
            return Ok(None);
        };
        let receiver = match parameters.first() {
            Some(Type::Reference { .. }) if borrowed => {
                self.evaluate(object, environment.clone())?
            }
            Some(Type::Reference { mutable, .. }) => {
                if matches!(
                    object.as_ref(),
                    Expr::Variable { .. }
                        | Expr::Member { .. }
                        | Expr::Index { .. }
                        | Expr::Unary {
                            operator: UnaryOp::Dereference,
                            ..
                        }
                ) {
                    self.resolve_place(object, environment, *span)?
                        .borrow(*mutable, *span)?
                } else {
                    let value = self.evaluate(object, environment.clone())?;
                    let storage = Rc::new(RefCell::new(
                        crate::environment::StorageSlot::uninitialized(*mutable),
                    ));
                    storage.borrow_mut().initialize(value);
                    Value::from_reference(Rc::new(ReferenceValue::new_storage(storage, *mutable)))
                }
            }
            _ => self.evaluate(object, environment.clone())?,
        };
        let selector = TraitMethodSelector {
            trait_name: required.clone(),
            method_name: name.clone(),
            target: Some(target),
            environment: environment.clone(),
        };
        self.bind_qualified_trait_method(&selector, &receiver, *span)
            .map(Some)
    }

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
