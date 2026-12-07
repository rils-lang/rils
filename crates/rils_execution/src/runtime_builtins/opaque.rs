//! Ownership and type conversion for explicitly mapped opaque native wrappers.

use std::rc::Rc;

use rils_native::OpaqueNative;
use rils_value::{DynamicLayout, DynamicProjection, DynamicValue};

use super::NativeOwnedContext;
use crate::{
    Type, Value,
    value::{
        HostType, ReferenceValue, native_receiver::NativeReceiver, record_codec::NativeRecordCodec,
    },
};
use rils_stdlib::native::bridge::NativeOutput;

mod signature;

#[cfg(test)]
#[path = "../../tests/unit/opaque_output.rs"]
mod tests;

pub(super) struct Call {
    signature: signature::Signature,
    parameters: Vec<Rc<DynamicLayout>>,
    codec: NativeRecordCodec,
    hosts: Vec<Rc<HostType>>,
    receiver: Option<NativeReceiver>,
}

impl Call {
    pub(super) fn owned<R: OpaqueNative>(
        site: &super::MemberSite,
        arguments: &[Value],
        context: &NativeOwnedContext,
        expected: Option<&Type>,
        has_receiver: bool,
    ) -> Result<Self, String> {
        let (owner, member) = signature::member::<R>(site)?;
        signature::validate_arity(member, arguments.len(), has_receiver)?;
        let mut codec = NativeRecordCodec::with_definitions(&context.structs, &context.enums)
            .with_owned_conversion();
        let receiver = if member.receiver == Some(rils_builtins::ReceiverMode::Shared) {
            Some(Self::borrow_receiver::<R>(&arguments[0], &mut codec)?)
        } else {
            None
        };
        let receiver_type = if let Some(receiver) = &receiver {
            Some(receiver.descriptor().layout().rils_type().clone())
        } else if has_receiver {
            Some(Type::of_value(&arguments[0]).ok_or("opaque receiver has no concrete type")?)
        } else {
            None
        };
        let values = &arguments[usize::from(has_receiver)..];
        let types = values
            .iter()
            .map(|value| Type::of_value(value).ok_or("opaque argument has no concrete type"))
            .collect::<Result<Vec<_>, _>>()?;
        let signature = signature::Signature::resolve::<R>(
            owner,
            member,
            receiver_type.as_ref(),
            &types,
            expected,
        )?;
        if has_receiver && receiver.is_none() {
            let actual = codec.layout_for_value(&arguments[0], &signature.owner, &context.hosts)?;
            let expected = R::layout(&signature.owner)?;
            if !actual.compatible_with(&expected) {
                return Err("opaque receiver has a different native layout".into());
            }
        }
        let parameters = values
            .iter()
            .zip(&signature.parameters)
            .map(|(value, ty)| codec.layout_for_value(value, ty, &context.hosts))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            signature,
            parameters,
            codec,
            hosts: context.hosts.clone(),
            receiver,
        })
    }

    pub(super) fn borrowed<R: OpaqueNative>(
        site: &super::MemberSite,
        value: &Value,
    ) -> Result<Self, String> {
        Self::borrowed_with_mode::<R>(site, value, rils_builtins::ReceiverMode::Shared)
    }

    pub(super) fn borrowed_mut<R: OpaqueNative>(
        site: &super::MemberSite,
        value: &Value,
    ) -> Result<Self, String> {
        if !value
            .as_reference()
            .is_some_and(|reference| reference.mutable)
        {
            return Err("mutable opaque call requires a mutable reference receiver".into());
        }
        Self::borrowed_with_mode::<R>(site, value, rils_builtins::ReceiverMode::Mutable)
    }

    fn borrowed_with_mode<R: OpaqueNative>(
        site: &super::MemberSite,
        value: &Value,
        expected_mode: rils_builtins::ReceiverMode,
    ) -> Result<Self, String> {
        let (owner, member) = signature::member::<R>(site)?;
        signature::validate_arity(member, 1, true)?;
        if member.receiver != Some(expected_mode) {
            return Err("opaque borrowed call receiver mode differs from its declaration".into());
        }
        let mut codec = NativeRecordCodec::new().with_owned_conversion();
        let receiver = Self::borrow_receiver::<R>(value, &mut codec)?;
        let signature = signature::Signature::resolve::<R>(
            owner,
            member,
            Some(receiver.descriptor().layout().rils_type()),
            &[],
            None,
        )?;
        Ok(Self {
            signature,
            parameters: Vec::new(),
            codec,
            hosts: Vec::new(),
            receiver: Some(receiver),
        })
    }

    fn borrow_receiver<R: OpaqueNative>(
        value: &Value,
        codec: &mut NativeRecordCodec,
    ) -> Result<NativeReceiver, String> {
        let receiver =
            NativeReceiver::from_value(value)?.ok_or("expected opaque native receiver")?;
        let layout = receiver.descriptor().layout();
        let expected = R::layout(layout.rils_type())?;
        if !layout.compatible_with(&expected) {
            return Err("opaque receiver has a different native layout".into());
        }
        receiver.with(|view| codec.retain_view_declarations(&receiver.codec_handle(), view))??;
        Ok(receiver)
    }

    pub(super) fn shared<R: OpaqueNative, O>(
        &self,
        callback: impl FnOnce(&R) -> O,
    ) -> Result<O, String> {
        let receiver = self
            .receiver
            .as_ref()
            .ok_or("opaque call has no shared receiver")?;
        R::layout(&self.signature.owner)?;
        receiver.with(|view| view.with_rust(callback))?
    }

    pub(super) fn take<R: OpaqueNative>(&mut self, value: Value) -> Result<R, String> {
        let layout = R::layout(&self.signature.owner)?;
        let actual = self
            .codec
            .layout_for_value(&value, &self.signature.owner, &self.hosts)?;
        if !actual.compatible_with(&layout) {
            return Err("opaque owned receiver has a different native layout".into());
        }
        self.codec
            .into_native(value, layout)?
            .into_rust::<R>()
            .map_err(|failure| failure.1)
    }

    pub(super) fn argument(&mut self, value: Value, index: usize) -> Result<DynamicValue, String> {
        let layout = self
            .parameters
            .get(index)
            .ok_or("opaque argument index is out of bounds")?;
        self.codec.into_native(value, layout.clone())
    }

    pub(super) fn result_type(&self) -> Type {
        self.signature.result.clone()
    }

    pub(super) fn fresh_result_context(&mut self) {
        self.codec = NativeRecordCodec::new().with_owned_conversion();
    }

    /// Publish declarations acquired from owned inputs after a successful mutation.
    pub(super) fn commit_receiver_context(&self) -> Result<(), String> {
        self.receiver
            .as_ref()
            .ok_or("native call has no receiver to update")?
            .commit_codec(&self.codec)
    }

    pub(super) fn finish_projection(
        self,
        projection: DynamicProjection,
        mutable: bool,
    ) -> Result<Value, String> {
        let Type::Reference {
            mutable: declared_mutable,
            inner,
        } = &self.signature.result
        else {
            return Err("native projection result requires a reference declaration".into());
        };
        if *declared_mutable != mutable || projection.is_mutable() != mutable {
            return Err("native projection mutability differs from its declaration".into());
        }
        let receiver = Rc::new(
            self.receiver
                .ok_or("native projection requires a borrowed receiver")?,
        );
        let reference = ReferenceValue::new_native_projection(
            projection,
            mutable,
            receiver.clone(),
            receiver.codec_handle(),
        )?;
        let actual = reference
            .native_layout()?
            .ok_or("native projection has no layout")?;
        if !inner.is_concrete_type() || actual.rils_type() != inner.as_ref() {
            return Err("native projection layout differs from its declaration".into());
        }
        // The checked projection already carries the physical child layout,
        // including host policies that need not exist in a global registry.
        self.codec.registered_type(&actual)?;
        Ok(Value::from_reference(Rc::new(reference)))
    }

    pub(super) fn opaque<R: OpaqueNative>(
        &self,
        result: R,
        ty: &Type,
    ) -> Result<DynamicValue, String> {
        DynamicValue::from_rust(R::layout(ty)?, result)
    }

    pub(super) fn scalar<R: NativeOutput>(
        &mut self,
        result: R,
        ty: &Type,
    ) -> Result<DynamicValue, String> {
        let value = super::output::value(result)?;
        let layout = self.codec.layout_for_value(&value, ty, &self.hosts)?;
        self.codec.into_native(value, layout)
    }

    pub(super) fn dynamic(&self, result: DynamicValue, ty: &Type) -> Result<DynamicValue, String> {
        if !ty.is_concrete_type() || result.descriptor().rils_type() != ty {
            return Err(format!(
                "opaque method result expects {ty}, found {}",
                result.descriptor().rils_type()
            ));
        }
        self.codec.registered_type(result.descriptor())?;
        Ok(result)
    }

    pub(super) fn option(
        &self,
        ty: &Type,
        child: Option<DynamicValue>,
    ) -> Result<DynamicValue, String> {
        let Type::Option(item) = ty else {
            return Err(format!("opaque optional result expects Option, found {ty}"));
        };
        match child {
            Some(child) => {
                let child = self.dynamic(child, item)?;
                DynamicValue::some(DynamicLayout::option(child.layout_handle())?, child)
            }
            None => DynamicValue::none(DynamicLayout::option(
                self.codec.resolve_layout(item, &self.hosts)?,
            )?),
        }
    }

    pub(super) fn finish(self, result: DynamicValue) -> Result<Value, String> {
        let result = self.dynamic(result, &self.signature.result)?;
        self.codec.from_native(result)
    }
}
