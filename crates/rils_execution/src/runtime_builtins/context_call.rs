//! Generic execution services for declared context methods.
use rils_native::{NativeCallContext, NativeRead};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue, DynamicValueRef};
use std::{cell::RefCell, rc::Rc};

use super::NativeCallError;
use crate::{
    Type, Value,
    environment::StorageSlot,
    value::{
        ReferenceValue, borrowed, native_instance::NativeInstancePlace,
        native_receiver::NativeReceiver, record_codec::NativeRecordCodec,
    },
};

pub type TraitCallback<'a, E> =
    dyn FnMut(&Value, &str, &str, Vec<Value>) -> Result<Option<Value>, E> + 'a;

pub fn same_trait(left: &str, right: &str) -> bool {
    left == right
        || rils_frontend::standard_library::builtin_trait_name(left).is_some_and(|left| {
            Some(left) == rils_frontend::standard_library::builtin_trait_name(right)
        })
}

pub(crate) struct Context<'a, E> {
    callback: &'a mut TraitCallback<'a, E>,
    codec: NativeRecordCodec,
    hosts: Vec<Rc<crate::value::HostType>>,
}

impl<'a, E> Context<'a, E> {
    pub(crate) fn new(
        arguments: &[Value],
        callback: &'a mut TraitCallback<'a, E>,
    ) -> Result<Self, String> {
        let mut context = Self {
            callback,
            codec: NativeRecordCodec::default(),
            hosts: Vec::new(),
        };
        for argument in arguments {
            context.retain(argument)?;
        }
        Ok(context)
    }

    fn retain(&mut self, value: &Value) -> Result<(), String> {
        if let Some(host) = value.host_type_definition()? {
            self.hosts.push(host);
        }
        if let Value::Native(object) = value {
            self.codec
                .register_native_type(object.descriptor_handle())?;
        }
        if let Some(source) = borrowed::native_codec(value)? {
            borrowed::with_referent(value, |read| match read {
                borrowed::Read::View(view) => self
                    .codec
                    .retain_layout_declarations(&source, view.layout()?.as_ref()),
                _ => Ok(()),
            })??;
        }
        Ok(())
    }
}

pub fn read_native<R>(
    value: &Value,
    callback: impl FnOnce(NativeRead<'_>) -> Result<R, String>,
) -> Result<R, String> {
    borrowed::with_referent(value, |value| {
        callback(match value {
            borrowed::Read::View(view) => NativeRead::View(view),
            borrowed::Read::Leaf(leaf) => NativeRead::Leaf(leaf),
            borrowed::Read::Host(host) => NativeRead::Host(Type::named(&host.type_definition.name)),
        })
    })?
}

pub fn publish_native(value: DynamicValue) -> Result<Value, String> {
    crate::value::native_instance::from_native(value, Rc::new(NativeRecordCodec::default()))
}

pub fn call<E>(
    symbol: &str,
    arguments: &[Value],
    callback: &mut TraitCallback<'_, E>,
) -> Option<Result<Value, NativeCallError<E>>> {
    if !super::native::is_context_symbol(symbol) {
        return None;
    }
    let mut context = match Context::new(arguments, callback) {
        Ok(context) => context,
        Err(error) => return Some(Err(error.into())),
    };
    super::native::call_context_symbol(symbol, arguments, &mut context)
}

impl<E> NativeCallContext for Context<'_, E> {
    type Value = Value;
    type Error = NativeCallError<E>;

    fn read<R>(
        &self,
        value: &Value,
        callback: impl FnOnce(NativeRead<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error> {
        read_native(value, callback).map_err(Into::into)
    }

    fn with_mut<T: 'static, R>(
        &self,
        value: &Value,
        callback: impl FnOnce(&mut T) -> R,
    ) -> Result<R, Self::Error> {
        let receiver = NativeReceiver::from_value(value)?.ok_or("expected native receiver")?;
        receiver
            .with_mut(|mut view| view.with_rust_mut(callback))?
            .map_err(Into::into)
    }

    fn read_view<R>(
        &self,
        view: DynamicValueRef<'_>,
        callback: impl FnOnce(NativeRead<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error> {
        if view.layout()?.is_rust_type::<Rc<ReferenceValue>>() {
            let reference = view.with_rust::<Rc<ReferenceValue>, _>(Rc::clone)?;
            self.read(&Value::from_reference(reference), callback)
        } else {
            callback(NativeRead::View(view)).map_err(Into::into)
        }
    }

    fn invoke_native_view(
        &self,
        receiver: DynamicValueRef<'_>,
        method: &str,
        arguments: &[Value],
    ) -> Result<Option<Value>, Self::Error> {
        let layout = receiver.layout()?;
        if layout.is_rust_type::<Rc<ReferenceValue>>() {
            let reference = receiver.with_rust::<Rc<ReferenceValue>, _>(Rc::clone)?;
            return self.invoke_native(&Value::from_reference(reference), method, arguments);
        }
        let Some(descriptor) = self.codec.registered_type(&layout)? else {
            return Ok(None);
        };
        descriptor
            .call_view(receiver, method, arguments)
            .transpose()
            .map_err(Into::into)
    }

    fn project(&self, value: &Value, step: DynamicPathStep) -> Result<Value, Self::Error> {
        let reference = if let Some(reference) = value.as_reference() {
            reference
                .project_native_step(step)?
                .ok_or("value has no native projection")?
                .reborrow(false)?
        } else if let Value::Dynamic(object) = value {
            NativeInstancePlace::new(object.clone().into_shared())?
                .project(step)?
                .borrow(false, None)?
        } else {
            return Err("value has no native projection".into());
        };
        Ok(Value::from_reference(Rc::new(reference)))
    }

    fn reference(&self, value: Value, mutable: bool) -> Result<Value, Self::Error> {
        if let Some(reference) = value.as_reference() {
            return Ok(Value::from_reference(Rc::new(reference.reborrow(mutable)?)));
        }
        let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(mutable)));
        slot.borrow_mut().initialize(value);
        Ok(Value::from_reference(Rc::new(ReferenceValue::new_storage(
            slot, mutable,
        ))))
    }

    fn publish(&self, value: DynamicValue) -> Result<Value, Self::Error> {
        crate::value::native_instance::from_native(value, Rc::new(self.codec.clone()))
            .map_err(Into::into)
    }

    fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, Self::Error> {
        self.codec
            .resolve_layout(ty, &self.hosts)
            .map_err(Into::into)
    }

    fn invoke_trait(
        &mut self,
        receiver: &Value,
        trait_name: &str,
        method: &str,
        arguments: Vec<Value>,
    ) -> Result<Option<Value>, Self::Error> {
        let result = (self.callback)(receiver, trait_name, method, arguments)
            .map_err(NativeCallError::Callback)?;
        if let Some(value) = &result {
            self.retain(value)?;
        }
        Ok(result)
    }

    fn invoke_native(
        &self,
        receiver: &Value,
        method: &str,
        arguments: &[Value],
    ) -> Result<Option<Value>, Self::Error> {
        if !crate::value::native_ops::has_method(receiver, method)? {
            return Ok(None);
        }
        if let Some(reference) = receiver.as_reference() {
            return reference
                .call_native(method, arguments)
                .map(Some)
                .map_err(Into::into);
        }
        match receiver {
            Value::Native(object) => object
                .call(method, arguments)
                .transpose()
                .map_err(Into::into),
            Value::Dynamic(object) => {
                let codec = object
                    .descriptor()
                    .metadata::<NativeRecordCodec>()
                    .ok_or("native receiver has no declaration context")?;
                let descriptor = codec
                    .registered_type(object.descriptor().layout())?
                    .ok_or("native receiver has no method descriptor")?;
                object
                    .with(|value| descriptor.call_view(value.view(), method, arguments))?
                    .transpose()
                    .map_err(Into::into)
            }
            _ => Ok(None),
        }
    }
}

/// Prepare a shared method receiver, following nested lexical references.
pub fn receiver_reference(value: &Value) -> Result<Value, String> {
    use crate::value::{ReferenceValue, borrowed::Read};
    if let Some(mut reference) = value.as_reference() {
        loop {
            let nested = reference.with_borrowed_target(|target| match target {
                Read::View(view) if view.layout()?.is_rust_type::<Rc<ReferenceValue>>() => {
                    view.with_rust::<Rc<ReferenceValue>, _>(Rc::clone).map(Some)
                }
                Read::Leaf(leaf) if leaf.is_rust_type::<Rc<ReferenceValue>>() => {
                    leaf.with_rust::<Rc<ReferenceValue>, _>(Rc::clone).map(Some)
                }
                _ => Ok(None),
            })??;
            match nested {
                Some(inner) => reference = inner,
                None => return Ok(Value::from_reference(reference)),
            }
        }
    }
    let slot = Rc::new(std::cell::RefCell::new(
        crate::environment::StorageSlot::uninitialized(false),
    ));
    slot.borrow_mut().initialize(value.clone());
    Ok(Value::from_reference(Rc::new(ReferenceValue::new_storage(
        slot, false,
    ))))
}
