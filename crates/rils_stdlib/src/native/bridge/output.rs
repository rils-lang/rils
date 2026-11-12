//! A prepared output owns layouts and converters, never a runtime value or context.
use std::rc::Rc;

use super::{DynamicLayout, DynamicValue, NativeOutput, Type};

mod cache;
pub use cache::{OutputPlans, OutputRef};

pub type NativeGenerator = Box<dyn Iterator<Item = Result<DynamicValue, String>>>;
type Encoder<T> = dyn Fn(T, Rc<DynamicLayout>) -> Result<DynamicValue, String>;

pub struct OutputPlan<T> {
    layout: Rc<DynamicLayout>,
    encode: Box<Encoder<T>>,
}

impl<T> OutputPlan<T> {
    pub fn new(
        layout: Rc<DynamicLayout>,
        encode: impl Fn(T, Rc<DynamicLayout>) -> Result<DynamicValue, String> + 'static,
    ) -> Self {
        Self {
            layout,
            encode: Box::new(encode),
        }
    }

    pub fn layout(&self) -> &Rc<DynamicLayout> {
        &self.layout
    }

    pub fn encode(&self, value: T) -> Result<DynamicValue, String> {
        let value = (self.encode)(value, self.layout.clone())?;
        if !std::ptr::eq(value.descriptor(), self.layout.as_ref())
            && !self.layout.compatible_with(value.descriptor())
        {
            return Err("native output converter returned a conflicting layout".into());
        }
        Ok(value)
    }
}

/// The backend resolves layouts and encapsulates native generators. Implementations
/// may cache plans by Rust TypeId within this declaration context. Preparing a plan
/// must not advance its generator or retain the context in a cached closure.
pub trait OutputContext {
    fn register<T: NativeOutput>(&self) -> Result<(), String>
    where
        Self: Sized,
    {
        T::register(self)
    }
    fn register_generator(&self, _ty: &Type) -> Result<(), String> {
        Ok(())
    }
    fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String>;
    fn plan<T: NativeOutput>(&self) -> Result<OutputRef<T>, String>;
    fn generator_plan(&self, ty: Type, item: Type) -> Result<OutputPlan<NativeGenerator>, String>;
}
