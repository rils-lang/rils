use super::*;
use crate::environment::StorageSlot;

pub(super) fn resolve_numeric_member(value: &Value, name: &str) -> Option<Value> {
    let method = match super::helpers::receiver_type(value) {
        Some(Type::Integer(_)) => rils_builtins::integer_method(name).map(|method| method.symbol),
        Some(Type::Float(_)) => rils_builtins::float_method(name).map(|method| method.symbol),
        _ => None,
    }?;
    Some(Value::from_callable(Rc::new(BuiltinBoundMethod {
        receiver: Rc::new(value.clone()),
        method: BuiltinMethod::Native(method),
    })))
}

pub(in crate::interpreter) fn borrow_temporary_receiver(value: Value, mutable: bool) -> Value {
    let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(mutable)));
    storage.borrow_mut().initialize(value);
    Value::from_reference(Rc::new(ReferenceValue::new_storage(storage, mutable)))
}

pub(super) fn resolve_host_or_builtin_member(
    value: &Value,
    name: &str,
    span: Span,
) -> Result<Option<Value>, RuntimeError> {
    if let Some((method, mode)) = builtin_runtime_member(value, name) {
        if mode == rils_builtins::ReceiverMode::Mutable
            && value
                .as_reference()
                .is_some_and(|reference| !reference.mutable)
        {
            return Err(RuntimeError::new(
                format!("method `{name}` requires `&mut self`"),
                span,
            ));
        }
        let receiver = match mode {
            rils_builtins::ReceiverMode::Shared if value.as_reference().is_none() => {
                borrow_temporary_receiver(value.clone(), false)
            }
            rils_builtins::ReceiverMode::Mutable if value.as_reference().is_none() => {
                borrow_temporary_receiver(value.clone(), true)
            }
            _ => value.clone(),
        };
        return Ok(Some(Value::from_callable(Rc::new(BuiltinBoundMethod {
            receiver: Rc::new(receiver),
            method,
        }))));
    }
    let Some(definition) = value
        .host_type_definition()
        .map_err(|message| RuntimeError::new(message, span))?
    else {
        return Ok(None);
    };
    let function = definition
        .methods
        .borrow()
        .get(name)
        .cloned()
        .ok_or_else(|| {
            RuntimeError::new(
                format!("type `{}` has no method `{name}`", definition.name),
                span,
            )
        })?;
    Ok(Some(Value::from_callable(Rc::new(HostBoundMethod {
        receiver: Rc::new(value.clone()),
        function,
    }))))
}

pub(in crate::interpreter) fn take_struct_field(
    object: &rils_execution::value::DynamicObject,
    index: usize,
    span: Span,
) -> Result<Value, RuntimeError> {
    rils_execution::value::native_instance::NativeInstancePlace::new(object.clone())
        .and_then(|place| {
            place.project_with_layout(|_| Ok(rils_value::DynamicPathStep::Field(index)))
        })
        .and_then(|place| place.take())
        .map_err(|message| RuntimeError::new(message, span))
}

pub(super) fn bind_rils_method(
    receiver: Value,
    methods: &std::cell::RefCell<HashMap<String, Rc<UserFunction>>>,
    trait_methods: &std::cell::RefCell<HashMap<String, HashMap<String, Rc<UserFunction>>>>,
    type_name: &str,
    name: &str,
    span: Span,
) -> Result<Value, RuntimeError> {
    let target = super::helpers::receiver_type(&receiver).unwrap_or(Type::Unknown);
    let function = select_method(methods, trait_methods, name, &target)
        .map_err(|message| RuntimeError::new(format!("method `{name}` {message}"), span))?;
    let Some(function) = function else {
        if name == "clone" {
            let receiver = if receiver.as_reference().is_none() {
                borrow_temporary_receiver(receiver, false)
            } else {
                receiver
            };
            return Ok(Value::from_callable(Rc::new(BuiltinBoundMethod {
                receiver: Rc::new(receiver),
                method: clone_method(),
            })));
        }
        return Err(RuntimeError::new(
            format!("type `{type_name}` has no member `{name}`"),
            span,
        ));
    };
    if function
        .parameters
        .first()
        .map(|parameter| parameter.name.as_str())
        != Some("self")
    {
        return Err(RuntimeError::new(
            format!("`{type_name}::{name}` is an associated function, not a method"),
            span,
        ));
    }
    let receiver = match function
        .parameters
        .first()
        .and_then(|parameter| parameter.type_annotation.as_ref())
    {
        Some(Type::Reference { mutable, .. }) if receiver.as_reference().is_none() => {
            borrow_temporary_receiver(receiver, *mutable)
        }
        _ => receiver,
    };
    Ok(Value::from_callable(Rc::new(BoundMethod {
        receiver: Rc::new(receiver),
        function,
    })))
}
