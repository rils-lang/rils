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
    pub(super) window: Option<(usize, usize)>,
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
        let window = value
            .as_reference()
            .map(|reference| reference.projection_referent())
            .transpose()?
            .and_then(|reference| reference.slice_window());
        let receiver =
            NativeReceiver::from_value(value)?.ok_or("call requires native sequence storage")?;
        schema.validate(receiver.descriptor().layout())?;
        let services = Services(receiver.codec());
        Ok(Self {
            receiver,
            schema,
            services,
            window,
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
    pub(crate) fn shared<R: StorageOutput>(
        self,
        shape: ResultShape,
        call: impl FnOnce(SharedAccess<'_>) -> Result<R, String>,
    ) -> Result<Value, String> {
        let window = self.window;
        let output = self.receiver.with(|view| {
            call(SharedAccess::new(view, self.schema, &self.services)?.with_window(window))
        })??;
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
