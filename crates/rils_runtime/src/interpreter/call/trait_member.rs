//! Bind a concrete trait method once without ordinary member-name selection.
use super::*;

impl Interpreter {
    pub(in crate::interpreter) fn bind_qualified_trait_method(
        &self,
        selector: &TraitMethodSelector,
        receiver: &Value,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let selector_trait_name = match &selector.trait_name {
            Type::Named { name, .. } => name.clone(),
            other => other.to_string(),
        };
        let builtin_trait =
            rils_frontend::standard_library::builtin_trait_name(&selector_trait_name);
        if let Some(function) = self.selected_builtin_impl_function(selector, receiver, span)? {
            return Ok(Value::from_callable(Rc::new(BoundMethod {
                receiver: Rc::new(receiver.clone()),
                function,
            })));
        }
        let actual = Type::of_value(receiver)
            .ok_or_else(|| RuntimeError::new("trait method receiver has no runtime type", span))?;
        let actual_target = match &actual {
            Type::Reference { inner, .. } => inner.as_ref(),
            actual => actual,
        };
        if let Some(expected) = &selector.target {
            let expected = expand_type_aliases(expected, &selector.environment, span)?;
            if !matches!(expected, Type::Variable(_) | Type::Unknown)
                && merge_types(&expected, actual_target).is_none()
            {
                return Err(RuntimeError::new(
                    format!("qualified trait method expects `{expected}`, found `{actual_target}`"),
                    span,
                ));
            }
        }
        let has_explicit_clone =
            if builtin_trait == Some("Clone") && selector.method_name == "clone" {
                match actual_target {
                    Type::Named { name, .. } => {
                        match selector.environment.borrow().get_declaration(name) {
                            Some(crate::value::Declaration::StructType(definition)) => definition
                                .trait_methods
                                .borrow()
                                .get("Clone")
                                .is_some_and(|methods| methods.contains_key("clone")),
                            Some(crate::value::Declaration::EnumType(definition)) => definition
                                .trait_methods
                                .borrow()
                                .get("Clone")
                                .is_some_and(|methods| methods.contains_key("clone")),
                            _ => false,
                        }
                    }
                    _ => false,
                }
            } else {
                false
            };
        if builtin_trait == Some("Clone")
            && selector.method_name == "clone"
            && !has_explicit_clone
            && type_implements_trait(actual_target, &selector_trait_name, &selector.environment)
        {
            return Ok(Value::from_callable(Rc::new(BuiltinBoundMethod {
                receiver: Rc::new(receiver.clone()),
                method: clone_method(),
            })));
        }
        if let Some(trait_name) = builtin_trait
            && let Some(trait_member) = rils_builtins::builtin(trait_name)
                .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
                .and_then(|declaration| declaration.member(&selector.method_name))
            && (rils_frontend::standard_library::builtin_trait_member_for_type(
                actual_target,
                trait_name,
                &selector.method_name,
            )
            .is_some()
                || crate::value::native_ops::has_registered_trait_methods(
                    receiver,
                    &selector.trait_name,
                )
                || (trait_member.native_bridge
                    && (rils_frontend::standard_library::builtin_owner_name(actual_target)
                        .is_some()
                        || !matches!(actual_target, Type::Named { .. }))
                    && !matches!(actual_target, Type::Named { name, .. } if selector.environment.borrow().is_declared_type(name))
                    && type_implements_trait(
                        actual_target,
                        &selector_trait_name,
                        &selector.environment,
                    )))
            && let Some(symbol) = trait_member.native_symbol
        {
            return Ok(Value::from_callable(Rc::new(BuiltinBoundMethod {
                receiver: Rc::new(receiver.clone()),
                method: BuiltinMethod::Native(symbol),
            })));
        }
        if let Some(method) = self.bind_qualified_builtin_default(
            receiver,
            &selector.trait_name,
            &selector.method_name,
            &selector.environment,
        ) {
            return Ok(method);
        }
        let Type::Named { name, .. } = actual_target else {
            return Err(RuntimeError::new(
                format!(
                    "type `{actual_target}` does not implement `{}::{}`",
                    selector_trait_name, selector.method_name
                ),
                span,
            ));
        };
        let target = selector
            .environment
            .borrow()
            .get_declaration(name)
            .ok_or_else(|| {
                RuntimeError::new(format!("unknown trait method target `{name}`"), span)
            })?;
        let template = selector
            .environment
            .borrow()
            .declaration_types()
            .trait_implementation_template(actual_target, &selector.trait_name)
            .map(|ty| ty.to_string())
            .unwrap_or_else(|| selector_trait_name.clone());
        let function = match target {
            crate::value::Declaration::StructType(definition) => definition
                .trait_methods
                .borrow()
                .get(&template)
                .and_then(|methods| methods.get(&selector.method_name))
                .cloned(),
            crate::value::Declaration::EnumType(definition) => definition
                .trait_methods
                .borrow()
                .get(&template)
                .and_then(|methods| methods.get(&selector.method_name))
                .cloned(),
            _ => None,
        }
        .ok_or_else(|| {
            RuntimeError::new(
                format!(
                    "type `{name}` does not implement `{}::{}`",
                    selector_trait_name, selector.method_name
                ),
                span,
            )
        })?;
        Ok(Value::from_callable(Rc::new(BoundMethod {
            receiver: Rc::new(receiver.clone()),
            function,
        })))
    }
}
