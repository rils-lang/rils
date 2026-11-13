//! Cached declaration-owned output plans and generic runtime handle publication.
use crate::{
    Type, Value,
    value::{NativeCursor, record_codec::NativeRecordCodec},
};
use rils_stdlib::native::bridge::{
    NativeBridge, NativeGenerator, NativeOutput, OutputContext, OutputPlan, OutputPlans, OutputRef,
};
use rils_value::{DynamicLayout, DynamicValue};
use std::{
    any::{Any, TypeId},
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
};

pub(crate) struct StandardBridge {
    pub(crate) declarations: super::NativeOwnedContext,
    codec: Rc<RefCell<NativeRecordCodec>>,
    plans: OutputPlans,
    outputs: RefCell<HashMap<TypeId, Rc<dyn Any>>>,
}

struct PreparedOutput<T> {
    plan: OutputRef<T>,
    codec: NativeRecordCodec,
}

impl StandardBridge {
    fn new() -> Self {
        let declarations = crate::standard_library::declarations::context();
        let codec = NativeRecordCodec::with_definitions(&declarations.structs, &declarations.enums);
        Self {
            declarations,
            codec: Rc::new(RefCell::new(codec)),
            plans: OutputPlans::default(),
            outputs: RefCell::new(HashMap::new()),
        }
    }
    fn prepared<T: NativeOutput>(&self) -> Result<Rc<PreparedOutput<T>>, String> {
        let key = TypeId::of::<T>();
        if let Some(plan) = self.outputs.borrow().get(&key) {
            return plan
                .clone()
                .downcast()
                .map_err(|_| "conflicting output plan cache entry".into());
        }
        let plan = self.plan::<T>()?;
        let mut codec = NativeRecordCodec::default();
        codec.retain_layout_declarations(&self.codec.borrow(), plan.layout()?.as_ref())?;
        let prepared = Rc::new(PreparedOutput { plan, codec });
        self.outputs.borrow_mut().insert(key, prepared.clone());
        Ok(prepared)
    }
}

impl OutputContext for StandardBridge {
    fn register<T: NativeOutput>(&self) -> Result<(), String> {
        self.plans.register::<T>(self)
    }
    fn register_generator(&self, ty: &Type) -> Result<(), String> {
        let descriptor = super::cursor::descriptor(ty)?;
        if self
            .codec
            .borrow()
            .registered_type(&descriptor.layout_handle())?
            .is_some()
        {
            return Ok(());
        }
        self.codec.borrow_mut().register_native_type(descriptor)
    }
    fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        self.codec.borrow().resolve_layout(ty, &[])
    }
    fn plan<T: NativeOutput>(&self) -> Result<OutputRef<T>, String> {
        self.plans.plan(self)
    }
    fn generator_plan(&self, ty: Type, item: Type) -> Result<OutputPlan<NativeGenerator>, String> {
        if super::cursor::item_type(&ty).as_ref() != Some(&item) {
            return Err("native generator result does not match its declared cursor item".into());
        }
        self.register_generator(&ty)?;
        let layout = self.layout(&ty)?;
        // Resolve only after every dependency has registered its native layout.
        // This declaration registry owns no output plans or execution values.
        let declarations = self.codec.clone();
        let prepared = OnceCell::<(Rc<DynamicLayout>, NativeRecordCodec)>::new();
        Ok(OutputPlan::new(layout, move |items, layout| {
            if prepared.get().is_none() {
                let source = declarations.borrow();
                let layout = source.resolve_layout(&item, &[])?;
                let mut codec = NativeRecordCodec::default();
                codec.retain_layout_declarations(&source, &layout)?;
                let _ = prepared.set((layout, codec));
            }
            let (item, codec) = prepared.get().expect("prepared generator output");
            let cursor = NativeCursor::from_generator(items, item.clone(), codec.clone())?;
            DynamicValue::from_rust(layout, cursor)
        }))
    }
}

impl NativeBridge for StandardBridge {
    type Value = Value;
    fn input<T: rils_stdlib::native::bridge::NativeInput>(
        &self,
        value: Value,
    ) -> Result<T, String> {
        super::input::owned(value)
    }
    fn with_ref<T: crate::RilsHostType, R>(
        &self,
        value: &Value,
        call: impl FnOnce(&T) -> R,
    ) -> Result<R, String> {
        crate::host_value::with_host_value(value, call)
    }
    fn output<T: NativeOutput>(&self, value: T) -> Result<Value, String> {
        let prepared = self.prepared::<T>()?;
        let value = prepared.plan.encode(value)?;
        prepared.codec.from_native(value)
    }
}

pub(crate) fn with_native_bridge<R>(call: impl FnOnce(&StandardBridge) -> R) -> R {
    thread_local! { static BRIDGE: StandardBridge = StandardBridge::new(); }
    BRIDGE.with(call)
}

pub(crate) fn value<T: NativeOutput>(value: T) -> Result<Value, String> {
    with_native_bridge(|bridge| bridge.output(value))
}

#[cfg(test)]
#[path = "../../tests/unit/native_output.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/unit/recursive_native_output.rs"]
mod recursive_tests;
