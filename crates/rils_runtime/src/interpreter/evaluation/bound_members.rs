//! Generic calls retain their declaring trait after substituting the receiver.
use super::super::*;

impl Interpreter {
    pub(super) fn evaluate_trait_call_member(
        &mut self,
        callee: &Expr,
        arguments: &[Expr],
        expected: Option<&Type>,
        environment: &EnvironmentRef,
    ) -> Result<Option<Value>, RuntimeError> {
        let Expr::Member {
            object,
            name,
            arguments: method_explicit,
            span,
        } = callee
        else {
            return Ok(None);
        };
        let Some(target) = self.constructor_type(object, environment)? else {
            return Ok(None);
        };
        let original = target.clone();
        let (target, crossed_deref) = environment
            .borrow()
            .declaration_types()
            .resolve_member_target(&target, name);
        let borrowed =
            (matches!(original, Type::Reference { .. }) && original != target) || crossed_deref;
        let has_builtin_return_or_multi = {
            let environment = environment.borrow();
            let declarations = environment.declaration_types();
            let is_return_inferred = matches!(name.as_str(), "into" | "try_into")
                && !declarations.has_inherent_method(&target, name);
            if is_return_inferred {
                true
            } else if let Some(candidates) = declarations.member_candidates(&target, name) {
                if !candidates.windows(2).all(|pair| {
                    matches!(
                        (&pair[0].0, &pair[1].0),
                        (Type::Named { name: left, .. }, Type::Named { name: right, .. })
                            if left == right
                    )
                }) {
                    return Ok(None);
                }
                if candidates.len() == 1
                    && (candidates.iter().any(|(_, result)| {
                        *result == rils_frontend::semantic::TraitObligation::Satisfied
                    }) || candidates
                        .iter()
                        .all(|(required, _)| required.is_concrete_type()))
                {
                    return Ok(None);
                }
                false
            } else {
                return Ok(None);
            }
        };
        let arg_types = arguments
            .iter()
            .map(|argument| self.constructor_type(argument, environment))
            .collect::<Result<Option<Vec<_>>, _>>()?;
        let Some(arg_types) = arg_types else {
            return Ok(None);
        };
        let candidates = environment
            .borrow()
            .declaration_types()
            .member_call_candidates_with_result(&target, name, &arg_types, expected);
        let [(required, _)] = candidates.as_slice() else {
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
        let has_source = environment
            .borrow()
            .source_trait_method(&target, required, name)
            .is_some();
        let has_builtin = environment
            .borrow()
            .declaration_types()
            .builtin_impl_method(&target, Some(required), name)
            .is_some();
        if !has_source && !has_builtin && !has_builtin_return_or_multi {
            return Ok(None);
        }
        let mode = environment
            .borrow()
            .declaration_types()
            .trait_receiver_mode(required, name);
        let receiver = self.evaluate_method_receiver(
            object,
            mode,
            borrowed,
            crossed_deref.then_some(&target),
            *span,
            environment,
        )?;
        let selector = TraitMethodSelector {
            trait_name: required.clone(),
            method_name: name.clone(),
            target: Some(target),
            environment: environment.clone(),
        };
        let bound = self.bind_qualified_trait_method(&selector, &receiver, *span)?;
        if !method_explicit.is_empty()
            && let Some(method) = bound.as_callable::<crate::value::BoundMethod>()
        {
            let specialized = self.specialize_user_function(
                method.function.clone(),
                None,
                method_explicit,
                environment,
                *span,
            )?;
            let function = specialized
                .into_callable::<UserFunction>()
                .expect("specialized user function");
            return Ok(Some(Value::from_callable(Rc::new(BoundMethod {
                receiver: method.receiver.clone(),
                function,
            }))));
        }
        Ok(Some(bound))
    }

    pub(super) fn evaluate_bound_member(
        &mut self,
        object: &Expr,
        member: &str,
        span: Span,
        environment: &EnvironmentRef,
    ) -> Result<Option<Value>, RuntimeError> {
        let Some(raw) = self
            .semantic_expression_ids
            .as_ref()
            .and_then(|ids| ids.get(object))
            .and_then(|id| self.typeck_results.as_ref()?.expression_type(id))
        else {
            return Ok(None);
        };
        let original = raw;
        let declarations = environment.borrow().declaration_types();
        let (raw_target, crossed_deref) = declarations.resolve_member_target(raw, member);
        let raw = &raw_target;
        let borrowed =
            (matches!(original, Type::Reference { .. }) && original != raw) || crossed_deref;
        let target = expand_resolved_type(raw, environment, span)?;
        let mut candidates = environment
            .borrow()
            .generic_member_candidates(raw, member)
            .into_iter()
            .map(|(required, _)| required)
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            candidates = declarations
                .member_candidates(&target, member)
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, result)| {
                    *result == rils_frontend::semantic::TraitObligation::Satisfied
                })
                .map(|(required, _)| required)
                .collect();
        }
        let [required] = candidates.as_slice() else {
            return Ok(None);
        };
        let Some(function) = environment
            .borrow()
            .source_trait_method(&target, required, member)
        else {
            return Ok(None);
        };
        let mode = declarations.trait_receiver_mode(required, member);
        let receiver = self.evaluate_method_receiver(
            object,
            mode,
            borrowed,
            crossed_deref.then_some(&target),
            span,
            environment,
        )?;
        Ok(Some(Value::from_callable(Rc::new(BoundMethod {
            receiver: Rc::new(receiver),
            function,
        }))))
    }
    fn evaluate_method_receiver(
        &mut self,
        object: &Expr,
        mode: Option<rils_builtins::ReceiverMode>,
        borrowed: bool,
        deref_target: Option<&Type>,
        span: Span,
        environment: &EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        use rils_builtins::ReceiverMode;
        if let Some(target_ty) = deref_target {
            let mutable = matches!(mode, Some(ReceiverMode::Mutable));
            let place =
                self.resolve_place_with_mutability(object, environment, span, true, mutable)?;
            let place = self.peel_place_deref_traits(
                place,
                mutable,
                |ty| ty != target_ty,
                environment,
                span,
            )?;
            return match mode {
                Some(ReceiverMode::Owned) => place.read(span),
                Some(ReceiverMode::Mutable) => place.borrow(true, span),
                _ => place.borrow(false, span),
            };
        }
        let mutable = match mode {
            Some(ReceiverMode::Shared) if borrowed => {
                return self.reborrow_method_receiver(object, false, span, environment);
            }
            Some(ReceiverMode::Mutable) if borrowed => {
                return self.reborrow_method_receiver(object, true, span, environment);
            }
            Some(ReceiverMode::Shared) => false,
            Some(ReceiverMode::Mutable) => true,
            _ => return self.evaluate(object, environment.clone()),
        };
        self.value_place(object, environment, span)?
            .borrow(mutable, span)
    }

    fn reborrow_method_receiver(
        &mut self,
        object: &Expr,
        mutable: bool,
        span: Span,
        environment: &EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        if matches!(
            object,
            Expr::Variable { .. }
                | Expr::Path { .. }
                | Expr::Member { .. }
                | Expr::Index { .. }
                | Expr::Unary {
                    operator: UnaryOp::Dereference,
                    ..
                }
        ) {
            return self
                .resolve_deref_operand(object, environment, span, true, mutable)?
                .borrow(mutable, span);
        }
        let value = self.evaluate(object, environment.clone())?;
        if let Some(reference) = value.as_reference() {
            let reborrowed = reference
                .reborrow(mutable)
                .map_err(|message| RuntimeError::new(message, span))?;
            return Ok(Value::from_reference(Rc::new(reborrowed)));
        }
        Ok(value)
    }
}
