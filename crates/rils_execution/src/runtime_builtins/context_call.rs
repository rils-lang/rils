//! Generic execution services for declared context methods.
use rils_native::{NativeCallContext, NativeRead};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue, DynamicValueMut, DynamicValueRef};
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
    dyn FnMut(&Value, &Type, &str, Vec<Value>) -> Result<Option<Value>, E> + 'a;

#[derive(Clone, Default)]
pub struct NativeServices {
    pub output: Option<Rc<crate::OutputHandler>>,
    pub error_output: Option<Rc<crate::OutputHandler>>,
    pub formatter: Option<Rc<crate::HostValueFormatter>>,
}

pub fn same_trait(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    let (left_name, left_arguments) = left
        .split_once('<')
        .map_or((left, ""), |(name, args)| (name, args));
    let (right_name, right_arguments) = right
        .split_once('<')
        .map_or((right, ""), |(name, args)| (name, args));
    left_arguments == right_arguments
        && rils_frontend::standard_library::builtin_trait_name(left_name).is_some_and(|left| {
            Some(left) == rils_frontend::standard_library::builtin_trait_name(right_name)
        })
}

pub(crate) enum ContextCallbacks<'a, E> {
    TraitOnly(&'a mut TraitCallback<'a, E>),
    Full(&'a mut dyn super::NativeCallbacks<E>),
}

pub(crate) struct Context<'a, E> {
    callbacks: ContextCallbacks<'a, E>,
    codec: NativeRecordCodec,
    hosts: Vec<Rc<crate::value::HostType>>,
    pub(super) services: NativeServices,
}

impl<'a, E> Context<'a, E> {
    pub(crate) fn new(
        arguments: &[Value],
        callback: &'a mut TraitCallback<'a, E>,
    ) -> Result<Self, String> {
        Self::with_declarations(arguments, callback, &super::NativeOwnedContext::default())
    }

    pub(super) fn with_declarations(
        arguments: &[Value],
        callback: &'a mut TraitCallback<'a, E>,
        declarations: &super::NativeOwnedContext,
    ) -> Result<Self, String> {
        Self::from_callbacks(
            arguments,
            ContextCallbacks::TraitOnly(callback),
            declarations,
        )
    }

    pub(super) fn with_callbacks(
        arguments: &[Value],
        callbacks: &'a mut dyn super::NativeCallbacks<E>,
        declarations: &super::NativeOwnedContext,
    ) -> Result<Self, String> {
        Self::from_callbacks(arguments, ContextCallbacks::Full(callbacks), declarations)
    }

    fn from_callbacks(
        arguments: &[Value],
        callbacks: ContextCallbacks<'a, E>,
        declarations: &super::NativeOwnedContext,
    ) -> Result<Self, String> {
        let mut context = Self {
            callbacks,
            codec: NativeRecordCodec::with_definitions(&declarations.structs, &declarations.enums),
            hosts: declarations.hosts.clone(),
            services: NativeServices::default(),
        };
        for argument in arguments {
            context.retain(argument)?;
        }
        Ok(context)
    }

    fn retain(&mut self, value: &Value) -> Result<(), String> {
        borrowed::with_referent(value, |read| {
            if let Some(host) = read.host_type_definition()? {
                self.hosts.push(host);
            }
            if let Value::Native(object) = value {
                let descriptor = object.descriptor_handle();
                let compatible = self
                    .codec
                    .resolve_layout(descriptor.rils_type(), &self.hosts)
                    .map_or(true, |layout| {
                        layout.compatible_with(&descriptor.layout_handle())
                    });
                if compatible {
                    self.codec.register_native_type(descriptor)?;
                }
            }
            if let borrowed::Read::View(view) = read
                && let Some(source) = borrowed::native_codec(value)?
            {
                self.codec.retain_view_declarations(&source, view)?;
            }
            Ok(())
        })?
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
            borrowed::Read::Str(text) => NativeRead::Str(text),
            borrowed::Read::Host(host) => NativeRead::Host(Type::named(&host.type_definition.name)),
        })
    })?
}

pub fn publish_native(value: DynamicValue) -> Result<Value, String> {
    crate::value::native_instance::from_native(value, Rc::new(NativeRecordCodec::default()))
}

/// Compare values through standard-library policy and the caller's trait dispatch.
pub fn compare_script<E>(
    left: &Value,
    right: &Value,
    callback: &mut TraitCallback<'_, E>,
) -> Result<std::cmp::Ordering, NativeCallError<E>> {
    let mut context = Context::new(&[left.clone(), right.clone()], callback)?;
    rils_stdlib::stdlib::comparison::context::compare(&mut context, left, right)
}

/// Compare values with full callback and declaration context (e.g. for `Iterator::{min, max}`).
pub fn compare_with_callbacks<E>(
    left: &Value,
    right: &Value,
    declarations: &super::NativeOwnedContext,
    callbacks: &mut impl super::NativeCallbacks<E>,
) -> Result<std::cmp::Ordering, NativeCallError<E>> {
    let mut context =
        Context::with_callbacks(&[left.clone(), right.clone()], callbacks, declarations)?;
    rils_stdlib::stdlib::comparison::context::compare(&mut context, left, right)
}

/// Clone a borrowed value through standard-library policy and full callback context (e.g. `Iterator::cloned`).
pub fn clone_with_callbacks<E>(
    value: &Value,
    declarations: &super::NativeOwnedContext,
    callbacks: &mut impl super::NativeCallbacks<E>,
) -> Result<Value, NativeCallError<E>> {
    let mut context =
        Context::with_callbacks(std::slice::from_ref(value), callbacks, declarations)?;
    rils_stdlib::stdlib::clone::context::clone(&mut context, std::slice::from_ref(value))
}

/// Compare through the declared PartialOrd implementation using the caller's context.
pub fn test_comparison<E>(
    left: &Value,
    operator: crate::ast::BinaryOp,
    right: &Value,
    declarations: &super::NativeOwnedContext,
    callback: &mut TraitCallback<'_, E>,
) -> Result<bool, NativeCallError<E>> {
    let mut context =
        Context::with_declarations(&[left.clone(), right.clone()], callback, declarations)?;
    rils_stdlib::stdlib::comparison::context::test_comparison(&mut context, left, operator, right)
}

pub fn test_partial_equal<E>(
    left: &Value,
    right: &Value,
    negate: bool,
    declarations: &super::NativeOwnedContext,
    callback: &mut TraitCallback<'_, E>,
) -> Result<bool, NativeCallError<E>> {
    let mut context =
        Context::with_declarations(&[left.clone(), right.clone()], callback, declarations)?;
    rils_stdlib::stdlib::comparison::context::test_partial_equal(&mut context, left, right, negate)
}

/// Resolve the storage slot of `key` in a `HashMap` or `BTreeMap` through declared trait callbacks.
pub fn lookup_map_slot<E>(
    is_hash_map: bool,
    owner: &Value,
    key: &Value,
    declarations: &super::NativeOwnedContext,
    callback: &mut TraitCallback<'_, E>,
) -> Result<Option<usize>, NativeCallError<E>> {
    let mut context =
        Context::with_declarations(&[owner.clone(), key.clone()], callback, declarations)?;
    if is_hash_map {
        rils_stdlib::storage::lookup::hash_map_lookup_slot(&mut context, owner, key)
    } else {
        rils_stdlib::storage::lookup::btree_map_lookup_slot(&mut context, owner, key)
    }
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

pub fn call_with_declarations<E>(
    symbol: &str,
    arguments: &[Value],
    declarations: &super::NativeOwnedContext,
    callback: &mut TraitCallback<'_, E>,
) -> Option<Result<Value, NativeCallError<E>>> {
    call_with_services(
        symbol,
        arguments,
        declarations,
        NativeServices::default(),
        callback,
    )
}

pub fn call_with_services<E>(
    symbol: &str,
    arguments: &[Value],
    declarations: &super::NativeOwnedContext,
    services: NativeServices,
    callback: &mut TraitCallback<'_, E>,
) -> Option<Result<Value, NativeCallError<E>>> {
    if !super::native::is_context_symbol(symbol) {
        return None;
    }
    let mut context = match Context::with_declarations(arguments, callback, declarations) {
        Ok(context) => context,
        Err(error) => return Some(Err(error.into())),
    };
    context.services = services;
    super::native::call_context_symbol(symbol, arguments, &mut context)
}

pub fn call_owned_with_declarations<E>(
    symbol: &str,
    arguments: Vec<Value>,
    declarations: &super::NativeOwnedContext,
    callback: &mut TraitCallback<'_, E>,
) -> Option<Result<Value, NativeCallError<E>>> {
    if !super::native::is_context_owned_symbol(symbol) {
        return None;
    }
    if let Err(error) = check_mutable_receiver(mutable_receiver_arity(symbol), &arguments) {
        return Some(Err(error.into()));
    }
    let mut context = match Context::with_declarations(&arguments, callback, declarations) {
        Ok(context) => context,
        Err(error) => return Some(Err(error.into())),
    };
    super::native::call_context_owned_symbol(symbol, arguments, &mut context)
}

pub fn call_owned_with_callbacks<E>(
    symbol: &str,
    arguments: Vec<Value>,
    declarations: &super::NativeOwnedContext,
    callbacks: &mut dyn super::NativeCallbacks<E>,
) -> Option<Result<Value, NativeCallError<E>>> {
    if !super::native::is_context_owned_symbol(symbol) {
        return None;
    }
    if let Err(error) = check_mutable_receiver(mutable_receiver_arity(symbol), &arguments) {
        return Some(Err(error.into()));
    }
    let mut context = match Context::with_callbacks(&arguments, callbacks, declarations) {
        Ok(context) => context,
        Err(error) => return Some(Err(error.into())),
    };
    super::native::call_context_owned_symbol(symbol, arguments, &mut context)
}

pub(super) fn mutable_receiver_arity(symbol: &str) -> Option<usize> {
    let (_, member) = rils_builtins::native_member_owner(symbol)?;
    (member.receiver == Some(rils_builtins::ReceiverMode::Mutable))
        .then_some(member.signature?.parameters.len() + 1)
}

pub(super) fn check_mutable_receiver(
    arity: Option<usize>,
    arguments: &[Value],
) -> Result<(), String> {
    if arity == Some(arguments.len())
        && !arguments
            .first()
            .and_then(Value::as_reference)
            .is_some_and(|reference| reference.mutable)
    {
        return Err("storage mutation requires a mutable reference".into());
    }
    Ok(())
}

fn mutable_storage(value: &Value) -> Result<NativeReceiver, String> {
    if !value
        .as_reference()
        .is_some_and(|reference| reference.mutable)
    {
        return Err("storage mutation requires a mutable reference".into());
    }
    NativeReceiver::from_value(value)?.ok_or_else(|| "expected native receiver".into())
}

impl<E> NativeCallContext for Context<'_, E> {
    type Value = Value;
    type Error = NativeCallError<E>;

    fn type_name(&self, value: &Value) -> String {
        value.type_name()
    }

    fn is_slice(&self, value: &Value) -> bool {
        value.as_reference().is_some_and(|reference| {
            reference
                .projection_referent()
                .map_or(reference.is_slice_view(), |inner| inner.is_slice_view())
        })
    }

    fn slice_window(&self, value: &Value) -> Result<Option<(usize, usize)>, Self::Error> {
        if let Some(reference) = value.as_reference() {
            return Ok(reference.projection_referent()?.slice_window());
        }
        Ok(None)
    }

    fn subslice(
        &self,
        receiver: &Value,
        start: usize,
        end: usize,
        mutable: bool,
    ) -> Result<Value, Self::Error> {
        let reference = if let Some(reference) = receiver.as_reference() {
            reference
        } else {
            receiver_reference(receiver)?
                .as_reference()
                .ok_or("expected array, Vec, or slice reference")?
        };
        let sliced = reference.subslice(start, end, mutable)?;
        Ok(Value::from_reference(Rc::new(sliced)))
    }

    fn format_value(
        &mut self,
        value: &Value,
        spec: &rils_frontend::format::FormatSpec,
    ) -> Result<String, Self::Error> {
        if let Some(formatter) = &self.services.formatter
            && let Some(rendered) = crate::formatting::format_host(value, spec, formatter.as_ref())?
        {
            return Ok(rendered);
        }
        if let Some(rendered) = rils_stdlib::stdlib::fmt::context::format_script(self, value, spec)?
        {
            return Ok(rendered);
        }
        crate::formatting::format_value(value, spec).map_err(Into::into)
    }

    fn write_output(&self, text: &str, newline: bool) -> Result<(), Self::Error> {
        let handler = self
            .services
            .output
            .clone()
            .unwrap_or_else(crate::output::default_output_handler);
        handler(text, newline).map_err(Into::into)
    }

    fn write_error_output(&self, text: &str, newline: bool) -> Result<(), Self::Error> {
        let handler = self
            .services
            .error_output
            .clone()
            .unwrap_or_else(crate::output::default_error_output_handler);
        handler(text, newline).map_err(Into::into)
    }

    fn read<R>(
        &self,
        value: &Value,
        callback: impl FnOnce(NativeRead<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error> {
        read_native(value, callback).map_err(Into::into)
    }

    fn read_once<R>(
        &self,
        value: &Value,
        callback: impl FnOnce(NativeRead<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error> {
        borrowed::with_read(value, true, |value| {
            callback(match value {
                borrowed::Read::View(view) => NativeRead::View(view),
                borrowed::Read::Leaf(leaf) => NativeRead::Leaf(leaf),
                borrowed::Read::Str(text) => NativeRead::Str(text),
                borrowed::Read::Host(host) => {
                    NativeRead::Host(Type::named(&host.type_definition.name))
                }
            })
        })?
        .map_err(Into::into)
    }

    fn read_pair<R>(
        &self,
        left: &Value,
        right: &Value,
        callback: impl FnOnce(NativeRead<'_>, NativeRead<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error> {
        borrowed::with_referent(left, |left| {
            borrowed::with_referent(right, |right| {
                let native = |read| match read {
                    borrowed::Read::View(view) => NativeRead::View(view),
                    borrowed::Read::Leaf(leaf) => NativeRead::Leaf(leaf),
                    borrowed::Read::Str(text) => NativeRead::Str(text),
                    borrowed::Read::Host(host) => {
                        NativeRead::Host(Type::named(&host.type_definition.name))
                    }
                };
                callback(native(left), native(right))
            })?
        })?
        .map_err(Into::into)
    }

    fn with_mut<T: 'static, R>(
        &self,
        value: &Value,
        callback: impl FnOnce(&mut T) -> R,
    ) -> Result<R, Self::Error> {
        if let Some(receiver) = NativeReceiver::from_value(value)? {
            return receiver
                .with_mut(|mut view| view.with_rust_mut(callback))?
                .map_err(Into::into);
        }
        if let Some(reference) = value.as_reference()
            && let Some(result) = reference.with_native_object_mut(callback)?
        {
            return Ok(result);
        }
        Err("expected native receiver".to_owned().into())
    }

    fn with_storage_mut<R>(
        &self,
        value: &Value,
        callback: impl FnOnce(DynamicValueMut<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error> {
        let receiver = mutable_storage(value)?;
        let result = receiver.with_mut(callback)?;
        receiver.commit_codec(&self.codec)?;
        result.map_err(Into::into)
    }

    fn install_storage_value<R>(
        &self,
        receiver: &Value,
        input: DynamicValue,
        install: impl FnOnce(DynamicValueMut<'_>, DynamicValue) -> Result<R, String>,
    ) -> Result<R, Self::Error> {
        let receiver = mutable_storage(receiver)?;
        let owner = receiver.codec_handle();
        let update = owner.prepare_view_declarations(&self.codec, input.view())?;
        let result = receiver.with_mut(|storage| install(storage, input))??;
        if let Some(update) = update {
            update.publish(&owner)?;
        }
        Ok(result)
    }

    fn encode_owned(
        &mut self,
        value: Value,
        layout: Rc<DynamicLayout>,
    ) -> Result<DynamicValue, Self::Error> {
        self.retain(&value)?;
        let mut codec = self.codec.clone().with_owned_conversion();
        let result = codec.into_native(value, layout)?;
        self.codec = codec;
        Ok(result)
    }

    fn clone_referent(&self, value: &Value) -> Result<Value, Self::Error> {
        if let Some(reference) = value.as_reference() {
            reference.clone_referent().map_err(Into::into)
        } else {
            value.clone_owned().map_err(Into::into)
        }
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
            if let Some(projected) = reference.project_native_step(step)? {
                projected.reborrow(false)?
            } else if let Some(Value::Dynamic(object)) = reference.external_snapshot()? {
                NativeInstancePlace::new(object.into_shared())?
                    .project(step)?
                    .borrow(false, None)?
            } else {
                return Err("value has no native projection".into());
            }
        } else if let Value::Dynamic(object) = value {
            NativeInstancePlace::new(object.clone().into_shared())?
                .project(step)?
                .borrow(false, None)?
        } else {
            return Err("value has no native projection".into());
        };
        Ok(Value::from_reference(Rc::new(reference)))
    }

    fn project_mut(&self, value: &Value, step: DynamicPathStep) -> Result<Value, Self::Error> {
        let reference = value
            .as_reference()
            .ok_or("mutable projection requires a mutable reference")?
            .project_native_step(step)?
            .ok_or("value has no native projection")?
            .reborrow(true)?;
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

    fn shared_reference(&self, value: &Value) -> Result<Value, Self::Error> {
        let receiver = receiver_reference(value)?;
        let reference = receiver.as_reference().ok_or("expected a reference")?;
        Ok(Value::from_reference(Rc::new(
            ReferenceValue::shared_reborrow(reference)?,
        )))
    }

    fn shared_reference_once(&self, value: &Value) -> Result<Value, Self::Error> {
        if let Some(reference) = value.as_reference() {
            return Ok(Value::from_reference(Rc::new(
                ReferenceValue::shared_reborrow(reference)?,
            )));
        }
        self.shared_reference(value)
    }

    fn mutable_reference(&self, value: &Value) -> Result<Value, Self::Error> {
        let reference = value.as_reference().ok_or("expected a mutable reference")?;
        let reference = reference.projection_referent()?;
        Ok(Value::from_reference(Rc::new(reference.reborrow(true)?)))
    }

    fn publish(&self, value: DynamicValue) -> Result<Value, Self::Error> {
        if value.descriptor().is_rust_value()
            && matches!(
                value.descriptor().rils_type(),
                Type::Unit
                    | Type::Bool
                    | Type::Char
                    | Type::String
                    | Type::Integer(_)
                    | Type::Float(_)
            )
        {
            return self.codec.from_native(value).map_err(Into::into);
        }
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
        trait_name: &Type,
        method: &str,
        arguments: Vec<Value>,
    ) -> Result<Option<Value>, Self::Error> {
        let result = match &mut self.callbacks {
            ContextCallbacks::TraitOnly(callback) => {
                (callback)(receiver, trait_name, method, arguments)
            }
            ContextCallbacks::Full(callbacks) => {
                callbacks.invoke_trait(receiver, trait_name, method, arguments)
            }
        }
        .map_err(NativeCallError::Callback)?;
        if let Some(value) = &result {
            self.retain(value)?;
        }
        Ok(result)
    }

    fn call_callable(
        &mut self,
        callee: &Value,
        arguments: Vec<Value>,
    ) -> Result<Value, Self::Error> {
        let ContextCallbacks::Full(callbacks) = &mut self.callbacks else {
            return Err("callable invocation is unavailable in this native context"
                .to_owned()
                .into());
        };
        let result = callbacks
            .invoke(callee, arguments)
            .map_err(NativeCallError::Callback)?;
        self.retain(&result)?;
        Ok(result)
    }

    fn invoke_native(
        &self,
        receiver: &Value,
        method: &str,
        arguments: &[Value],
    ) -> Result<Option<Value>, Self::Error> {
        if let Some(member) = crate::value::native_ops::declared_method(receiver, method) {
            let mut inputs = Vec::with_capacity(arguments.len() + 1);
            inputs.push(receiver.clone());
            inputs.extend_from_slice(arguments);
            if let Some(result) =
                super::call_native_symbol(member.native_symbol.expect("declared bridge"), &inputs)
            {
                return result.map(Some).map_err(Into::into);
            }
        }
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

    fn publish_owned_iterator(
        &self,
        iterator_type: Type,
        item_layout: Rc<DynamicLayout>,
        items: Vec<DynamicValue>,
    ) -> Result<Value, Self::Error> {
        let cursor =
            crate::value::NativeCursor::from_native(items, item_layout, self.codec.clone())?;
        Value::from_cursor(iterator_type, cursor).map_err(Into::into)
    }

    fn slice_str(&self, receiver: &Value, start: usize, end: usize) -> Result<Value, Self::Error> {
        let reference = if let Some(reference) = receiver.as_reference() {
            reference
        } else {
            receiver_reference(receiver)?
                .as_reference()
                .ok_or("expected string or str receiver")?
        };
        let sliced = reference.slice_str(start, end)?;
        Ok(Value::from_reference(Rc::new(sliced)))
    }

    fn slice_bytes(&self, receiver: &Value) -> Result<Value, Self::Error> {
        let reference = if let Some(reference) = receiver.as_reference() {
            reference
        } else {
            receiver_reference(receiver)?
                .as_reference()
                .ok_or("expected string or str receiver")?
        };
        let u8_ty = Type::Integer(crate::IntegerType::U8);
        let vec_ty = Type::Named {
            name: "Vec".into(),
            arguments: vec![u8_ty.clone()],
        };
        let vec_layout = self.layout(&vec_ty)?;
        let item_layout = DynamicLayout::copy_of::<u8>(u8_ty);
        let (bytes, guard) = reference.bytes_and_guard()?;
        let elements = bytes
            .into_iter()
            .map(|byte| DynamicValue::from_rust(item_layout.clone(), byte))
            .collect::<Result<Vec<_>, _>>()?;
        let sequence = DynamicValue::sequence(vec_layout, elements)?;
        let value = self.publish(sequence)?;
        let sliced = crate::value::ReferenceValue::new_guarded_slice(value, guard);
        Ok(Value::from_reference(Rc::new(sliced)))
    }
}

/// Prepare a shared method receiver, following nested lexical references.
pub fn receiver_reference(value: &Value) -> Result<Value, String> {
    use crate::value::ReferenceValue;
    if let Some(reference) = value.as_reference() {
        return Ok(Value::from_reference(reference.projection_referent()?));
    }
    let slot = Rc::new(std::cell::RefCell::new(
        crate::environment::StorageSlot::uninitialized(false),
    ));
    slot.borrow_mut().initialize(value.clone());
    Ok(Value::from_reference(Rc::new(ReferenceValue::new_storage(
        slot, false,
    ))))
}
