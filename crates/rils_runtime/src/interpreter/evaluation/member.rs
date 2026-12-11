use super::super::*;

impl Interpreter {
    pub(super) fn evaluate_member(
        &mut self,
        object: &Expr,
        field: &FieldAccess<'_>,
        span: Span,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let name = field.name;
        if let Some(value) = self.evaluate_bound_member(object, name, span, &environment)? {
            return Ok(value);
        }
        if let Some((place, mode)) = self.deref_member_receiver(object, name, &environment, span)? {
            return self.resolve_derefed_member(place, mode, field, &environment, span);
        }
        if let Expr::Variable {
            name: variable_name,
            ..
        } = object
            && let Some(reference) = environment.borrow().guard_ref(variable_name)
        {
            let value = Value::from_reference(reference);
            if let Some(member) = native_trait_member(&value, name, &environment) {
                return bind_native_trait_member(value, member, span);
            }
            return self.resolve_member(value, field, span);
        }
        if let Expr::Variable {
            name: variable_name,
            ..
        } = object
            && let Some(value) = environment.borrow().get(variable_name)
        {
            if value.as_reference().is_some() {
                // A reference binding already carries receiver mutability and
                // provenance. Reusing it also gives fields priority over methods.
                if let Some(member) = native_trait_member(&value, name, &environment) {
                    return bind_native_trait_member(value, member, span);
                }
                return self.resolve_member(value, field, span);
            }
            if let Value::Dynamic(object) = &value
                && let Some(index) = self
                    .field_index(field, object.descriptor().layout())
                    .map_err(|e| RuntimeError::new(e, span))?
            {
                return super::super::call::take_struct_field(object, index, span);
            }
            if let Value::HostObject(instance) = &value
                && instance.type_definition.methods.borrow().contains_key(name)
            {
                return self.resolve_member(value, field, span);
            }
            let builtin_borrow = super::super::call::builtin_runtime_member(&value, name)
                .map(|(_, receiver)| receiver)
                .or_else(|| super::super::call::builtin_default_receiver(&value, name))
                .or_else(|| {
                    let target = Type::of_value(&value)?;
                    self.builtin_impl_receiver(&target, name, &environment)
                })
                .and_then(|receiver| match receiver {
                    rils_builtins::ReceiverMode::Shared => Some(false),
                    rils_builtins::ReceiverMode::Mutable => Some(true),
                    rils_builtins::ReceiverMode::Owned => None,
                });
            if let Some(mutable) = builtin_borrow {
                let receiver =
                    self.reference_variable(variable_name, mutable, &environment, span)?;
                return self.resolve_member(receiver, field, span);
            }
            let method = selected_method(&value, name, span)?;
            if let Some(mutable) = method.as_ref().and_then(|method| {
                match method.parameters.first()?.type_annotation.as_ref()? {
                    Type::Reference { mutable, .. } => Some(*mutable),
                    _ => None,
                }
            }) {
                let receiver =
                    self.reference_variable(variable_name, mutable, &environment, span)?;
                return self.resolve_member(receiver, field, span);
            }
            if method.is_none()
                && let Some(member) = native_trait_member(&value, name, &environment)
            {
                let receiver = match member.receiver.expect("trait method has a receiver") {
                    rils_builtins::ReceiverMode::Owned => value,
                    rils_builtins::ReceiverMode::Shared => {
                        self.reference_variable(variable_name, false, &environment, span)?
                    }
                    rils_builtins::ReceiverMode::Mutable => {
                        self.reference_variable(variable_name, true, &environment, span)?
                    }
                };
                return bind_native_trait_member(receiver, member, span);
            }
            if method.is_none() && name == "clone" {
                let receiver = self.reference_variable(variable_name, false, &environment, span)?;
                return self.resolve_member(receiver, field, span);
            }
        }
        if matches!(object,Expr::Path{segments,..} if environment.borrow().data_owner(&segments.join("::")).is_some())
            || matches!(
                object,
                Expr::Member { .. }
                    | Expr::Index { .. }
                    | Expr::Unary {
                        operator: UnaryOp::Dereference,
                        ..
                    }
            )
        {
            let place = self.value_place(object, &environment, span)?;
            let place = match self.deref_place_member_receiver(place, name, &environment, span)? {
                Ok((derefed, mode)) => {
                    return self.resolve_derefed_member(derefed, mode, field, &environment, span);
                }
                Err(place) => place,
            };
            if let Some(owner) = place.native_owner(span)? {
                let layout = owner
                    .with_view(|view| view.layout())
                    .map_err(|message| RuntimeError::new(message, span))?
                    .map_err(|message| RuntimeError::new(message, span))?;
                let builtin = match layout.rils_type() {
                    Type::Option(_) => Some("Option"),
                    Type::Result(_, _) => Some("Result"),
                    Type::Named { name, .. } if layout.record_fields().is_none() => {
                        Some(name.as_str())
                    }
                    _ => None,
                }
                .and_then(|owner| rils_builtins::builtin_member(owner, name));
                if let Some(receiver) = builtin
                    .and_then(|member| member.receiver)
                    .or_else(|| self.builtin_impl_receiver(layout.rils_type(), name, &environment))
                {
                    let receiver = match receiver {
                        rils_builtins::ReceiverMode::Owned => place.read(span)?,
                        rils_builtins::ReceiverMode::Shared => place.borrow(false, span)?,
                        rils_builtins::ReceiverMode::Mutable => place.borrow(true, span)?,
                    };
                    return self.resolve_member(receiver, field, span);
                }
                if let Some(index) = self
                    .field_index(field, &layout)
                    .map_err(|message| RuntimeError::new(message, span))?
                {
                    return owner
                        .project_with_layout(|_| Ok(rils_value::DynamicPathStep::Field(index)))
                        .and_then(|place| place.take())
                        .map_err(|message| RuntimeError::new(message, span));
                }
            }
            if let Some(reference) = place.projection_guard(span)? {
                let projected = Value::from_reference(reference.clone());
                if let Some(projected) = reference
                    .project_native_field_with(|layout| self.field_index(field, layout))
                    .map_err(|message| RuntimeError::new(message, span))?
                {
                    return projected
                        .copy_native()
                        .map_err(|message| RuntimeError::new(message, span))?
                        .ok_or_else(|| {
                            RuntimeError::new("projected field has no native storage", span)
                        });
                }
                if let Some((_, mode)) =
                    super::super::call::builtin_runtime_member(&projected, name)
                {
                    let receiver = match mode {
                        rils_builtins::ReceiverMode::Owned => {
                            drop(projected);
                            drop(reference);
                            place.read(span)?
                        }
                        rils_builtins::ReceiverMode::Shared => {
                            reborrow_projected(&reference, false, span)?
                        }
                        rils_builtins::ReceiverMode::Mutable => {
                            reborrow_projected(&reference, true, span)?
                        }
                    };
                    return self.resolve_member(receiver, field, span);
                }
                let method = selected_method(&projected, name, span)?;
                if let Some(method) = method {
                    let receiver = match method
                        .parameters
                        .first()
                        .and_then(|parameter| parameter.type_annotation.as_ref())
                    {
                        Some(Type::Reference { mutable, .. }) => {
                            reborrow_projected(&reference, *mutable, span)?
                        }
                        _ => {
                            drop(projected);
                            drop(reference);
                            place.read(span)?
                        }
                    };
                    return self.resolve_member(receiver, field, span);
                }
                if let Some(member) = native_trait_member(&projected, name, &environment) {
                    let receiver = match member.receiver.expect("trait method has a receiver") {
                        rils_builtins::ReceiverMode::Owned => {
                            drop(projected);
                            drop(reference);
                            place.read(span)?
                        }
                        rils_builtins::ReceiverMode::Shared => {
                            reborrow_projected(&reference, false, span)?
                        }
                        rils_builtins::ReceiverMode::Mutable => {
                            reborrow_projected(&reference, true, span)?
                        }
                    };
                    return bind_native_trait_member(receiver, member, span);
                }
                if let Some(mode) = super::super::call::builtin_default_receiver(&projected, name)
                    .or_else(|| {
                        let Type::Reference { inner, .. } = Type::of_value(&projected)? else {
                            return None;
                        };
                        self.builtin_impl_receiver(&inner, name, &environment)
                    })
                {
                    let receiver = match mode {
                        rils_builtins::ReceiverMode::Owned => {
                            drop(projected);
                            drop(reference);
                            place.read(span)?
                        }
                        rils_builtins::ReceiverMode::Shared => {
                            reborrow_projected(&reference, false, span)?
                        }
                        rils_builtins::ReceiverMode::Mutable => {
                            reborrow_projected(&reference, true, span)?
                        }
                    };
                    return self.resolve_member(receiver, field, span);
                }
            }
            if name == "clone" {
                // Clone borrows every place, including an indexed projection.
                // Its receiver mode belongs to the trait declaration, not the
                // physical representation of the owner.
                let member = rils_builtins::builtin_member("Clone", name)
                    .expect("Clone::clone is declared by the standard library");
                let receiver = match member.receiver.expect("Clone::clone has a receiver") {
                    rils_builtins::ReceiverMode::Owned => place.read(span)?,
                    rils_builtins::ReceiverMode::Shared => place.borrow(false, span)?,
                    rils_builtins::ReceiverMode::Mutable => place.borrow(true, span)?,
                };
                return self.resolve_member(receiver, field, span);
            }
            let value = place.projection_receiver(span)?;
            let builtin_borrow = super::super::call::builtin_runtime_member(&value, name)
                .map(|(_, receiver)| receiver)
                .or_else(|| super::super::call::builtin_default_receiver(&value, name))
                .or_else(|| {
                    let target = Type::of_value(&value)?;
                    self.builtin_impl_receiver(&target, name, &environment)
                })
                .and_then(|receiver| match receiver {
                    rils_builtins::ReceiverMode::Shared => Some(false),
                    rils_builtins::ReceiverMode::Mutable => Some(true),
                    rils_builtins::ReceiverMode::Owned => None,
                });
            let method = selected_method(&value, name, span)?;
            let method_borrow = method.as_ref().and_then(|method| {
                match method.parameters.first()?.type_annotation.as_ref()? {
                    Type::Reference { mutable, .. } => Some(*mutable),
                    _ => None,
                }
            });
            if let Some(mutable) = builtin_borrow.or(method_borrow) {
                let receiver = place.borrow(mutable, span)?;
                return self.resolve_member(receiver, field, span);
            }
            if method.is_none()
                && let Some(member) = native_trait_member(&value, name, &environment)
            {
                let receiver = match member.receiver.expect("trait method has a receiver") {
                    rils_builtins::ReceiverMode::Owned => place.read(span)?,
                    rils_builtins::ReceiverMode::Shared => place.borrow(false, span)?,
                    rils_builtins::ReceiverMode::Mutable => place.borrow(true, span)?,
                };
                return bind_native_trait_member(receiver, member, span);
            }
        }
        let object = self.evaluate(object, environment.clone())?;
        if let Some(object_ty) = Type::of_value(&object)
            && environment
                .borrow()
                .declaration_types()
                .resolve_member_target(&object_ty, name)
                .1
        {
            let place = if let Some(reference) = object.as_reference() {
                super::place::Place::Reference { reference }
            } else {
                let slot = Rc::new(std::cell::RefCell::new(
                    crate::environment::StorageSlot::uninitialized(true),
                ));
                slot.borrow_mut().initialize(object);
                super::place::Place::Storage {
                    slot,
                    name: "<temporary>".into(),
                }
            };
            match self.deref_place_member_receiver(place, name, &environment, span)? {
                Ok((derefed, mode)) => {
                    return self.resolve_derefed_member(derefed, mode, field, &environment, span);
                }
                Err(place) => {
                    let object = place.read(span)?;
                    if let Some(member) = native_trait_member(&object, name, &environment) {
                        return bind_native_trait_member(object, member, span);
                    }
                    return self.resolve_member(object, field, span);
                }
            }
        }
        if let Some(member) = native_trait_member(&object, name, &environment) {
            return bind_native_trait_member(object, member, span);
        }
        self.resolve_member(object, field, span)
    }

    fn resolve_derefed_member(
        &mut self,
        place: super::place::Place,
        mode: Option<rils_builtins::ReceiverMode>,
        field: &FieldAccess<'_>,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let name = field.name;
        let receiver = match mode {
            Some(rils_builtins::ReceiverMode::Owned) => place.read(span)?,
            Some(rils_builtins::ReceiverMode::Mutable) => place.borrow(true, span)?,
            Some(rils_builtins::ReceiverMode::Shared) => place.borrow(false, span)?,
            None => {
                if name.parse::<usize>().is_ok() {
                    return self.read_field(place, field, environment, span);
                }
                place.borrow(false, span)?
            }
        };
        if let Some(member) = native_trait_member(&receiver, name, environment) {
            return bind_native_trait_member(receiver, member, span);
        }
        self.resolve_member(receiver, field, span)
    }
}

fn reborrow_projected(
    reference: &Rc<ReferenceValue>,
    mutable: bool,
    span: Span,
) -> Result<Value, RuntimeError> {
    reference
        .reborrow(mutable)
        .map(|reference| Value::from_reference(Rc::new(reference)))
        .map_err(|message| RuntimeError::new(message, span))
}

fn native_trait_member(
    value: &Value,
    name: &str,
    environment: &EnvironmentRef,
) -> Option<&'static rils_builtins::BuiltinMember> {
    if value.host_type_definition().ok().flatten().is_some()
        || super::super::call::builtin_runtime_member(value, name).is_some()
    {
        return None;
    }
    let is_declared = rils_execution::value::native_instance::value_definition(value)
        .ok()
        .flatten()
        .is_some();
    let target = rils_execution::runtime_type::receiver_type(value)?;
    if environment
        .borrow()
        .declaration_types()
        .builtin_impl_method(&target, None, name)
        .is_some()
    {
        // A declared source implementation executes its own body; the trait's
        // abstract native symbol is not an implementation for this receiver.
        return None;
    }
    let candidates: Vec<_> =
        rils_frontend::standard_library::native_trait_method_candidates(name, |owner| {
            super::super::type_check::type_implements_trait(&target, owner, environment)
        })
        .into_iter()
        .filter(|(_, member)| !is_declared || (!member.required && member.native_bridge))
        .collect();
    match candidates.as_slice() {
        [(_, member)]
            if rils_frontend::standard_library::builtin_member_receiver_available(
                &Type::of_value(value)?,
                member,
            ) =>
        {
            Some(*member)
        }
        _ => None,
    }
}

fn bind_native_trait_member(
    receiver: Value,
    member: &rils_builtins::BuiltinMember,
    span: Span,
) -> Result<Value, RuntimeError> {
    if member.receiver == Some(rils_builtins::ReceiverMode::Mutable)
        && receiver
            .as_reference()
            .is_some_and(|reference| !reference.mutable)
    {
        return Err(RuntimeError::new(
            format!("method `{}` requires `&mut self`", member.name),
            span,
        ));
    }
    let receiver = match member.receiver {
        Some(rils_builtins::ReceiverMode::Shared) if receiver.as_reference().is_none() => {
            super::super::call::borrow_temporary_receiver(receiver, false)
        }
        Some(rils_builtins::ReceiverMode::Mutable) if receiver.as_reference().is_none() => {
            super::super::call::borrow_temporary_receiver(receiver, true)
        }
        _ => receiver,
    };
    Ok(Value::from_callable(Rc::new(BuiltinBoundMethod {
        receiver: Rc::new(receiver),
        method: BuiltinMethod::Native(member.native_symbol.expect("native trait method")),
    })))
}

fn selected_method(
    value: &Value,
    name: &str,
    span: Span,
) -> Result<Option<Rc<UserFunction>>, RuntimeError> {
    let definition = rils_execution::value::native_instance::value_definition(value)
        .map_err(|message| RuntimeError::new(message, span))?;
    let target = rils_execution::runtime_type::receiver_type(value).unwrap_or(Type::Unknown);
    match definition {
        Some(crate::value::Declaration::StructType(definition)) => {
            super::super::call::select_method(
                &definition.methods,
                &definition.trait_methods,
                name,
                &target,
            )
        }
        Some(crate::value::Declaration::EnumType(definition)) => super::super::call::select_method(
            &definition.methods,
            &definition.trait_methods,
            name,
            &target,
        ),
        _ => Ok(None),
    }
    .map_err(|message| RuntimeError::new(format!("method `{name}` {message}"), span))
}
