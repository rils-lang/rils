//! Receiver access, ownership and parameter conversion for any declared sequence.
use super::{
    output::{ResultShape, StorageOutput},
    services::Services,
};
use crate::{
    Value,
    runtime_builtins::NativeOwnedContext,
    value::{native_receiver::NativeReceiver, record_codec::NativeRecordCodec},
};
use rils_stdlib::storage::{EntrySchema, MutableAccess, SharedAccess};
use rils_value::{DynamicValue, DynamicValueRef};
pub(crate) struct Call<'a> {
    pub(super) receiver: NativeReceiver,
    pub(super) schema: &'a EntrySchema,
    pub(super) services: Services,
}
impl<'a> Call<'a> {
    pub(crate) fn prepare(
        value: &Value,
        schema: &'a EntrySchema,
        mutable: bool,
    ) -> Result<Self, String> {
        if mutable
            && !value
                .as_reference()
                .is_some_and(|reference| reference.mutable)
        {
            return Err(format!(
                "{} mutation requires a mutable reference",
                schema.owner
            ));
        }
        let receiver =
            NativeReceiver::from_value(value)?.ok_or("call requires native sequence storage")?;
        schema.validate(receiver.descriptor().layout())?;
        let services = Services(receiver.codec());
        Ok(Self {
            receiver,
            schema,
            services,
        })
    }
    pub(super) fn parameter_layout(
        &self,
        parameter: usize,
    ) -> Result<std::rc::Rc<rils_value::DynamicLayout>, String> {
        self.schema
            .parameter_layout(self.receiver.descriptor().layout(), parameter)
    }
    pub(crate) fn encode(
        &mut self,
        value: Value,
        parameter: usize,
        context: &NativeOwnedContext,
    ) -> Result<DynamicValue, String> {
        let layout = self.parameter_layout(parameter)?;
        let mut codec = self.services.0.clone().with_owned_conversion();
        codec.retain_layout_declarations(
            &NativeRecordCodec::with_definitions(&context.structs, &context.enums),
            &layout,
        )?;
        let value = codec.into_native(value, layout)?;
        self.services = Services(codec);
        Ok(value)
    }
    pub(crate) fn consume(&mut self, value: Value) -> Result<OwnedSource, String> {
        let source = NativeReceiver::from_value(&value)?
            .ok_or("sequence argument requires native storage")?;
        if self.receiver.same_storage(&source) {
            return Err("sequence cannot consume itself".into());
        }
        if value.as_reference().is_some() {
            return Err("sequence argument requires an owned value".into());
        }
        if !self
            .receiver
            .descriptor()
            .layout()
            .compatible_with(source.descriptor().layout())
        {
            return Err("sequence argument has a different layout".into());
        }
        let services = Services(source.codec());
        source.with(|view| self.services.0.retain_view_declarations(&services.0, view))??;
        drop(source);
        let Value::Dynamic(value) = value else {
            return Err("sequence argument requires an owned value".into());
        };
        let payload = value.into_value().map_err(|error| error.1)?;
        Ok(OwnedSource { payload })
    }
    pub(crate) fn shared<R: StorageOutput>(
        self,
        shape: ResultShape,
        call: impl FnOnce(SharedAccess<'_>) -> Result<R, String>,
    ) -> Result<Value, String> {
        let output = self
            .receiver
            .with(|view| call(SharedAccess::new(view, self.schema, &self.services)?))??;
        output.into_value(shape, &self)
    }
    pub(crate) fn mutable<B: rils_stdlib::storage::SequenceStorage, R: StorageOutput>(
        self,
        shape: ResultShape,
        call: impl FnOnce(MutableAccess<'_, B>) -> Result<R, String>,
    ) -> Result<Value, String> {
        let owner = self.receiver.codec_handle();
        let source = &self.services.0;
        let output = self.receiver.with_mut(|view| {
            let storage = MutableAccess::new(view, self.schema)?;
            if owner.covers_declarations(source) {
                return call(storage);
            }
            let retain =
                |element: DynamicValueRef<'_>| owner.commit_view_declarations(source, element);
            call(storage.after_insert(&retain))
        })??;
        output.into_value(shape, &self)
    }
}
pub(crate) struct OwnedSource {
    payload: DynamicValue,
}
impl OwnedSource {
    pub(crate) fn access<'a, B: rils_stdlib::storage::SequenceStorage>(
        &'a mut self,
        schema: &'a EntrySchema,
    ) -> Result<MutableAccess<'a, B>, String> {
        MutableAccess::new(self.payload.view_mut(), schema)
    }
}
