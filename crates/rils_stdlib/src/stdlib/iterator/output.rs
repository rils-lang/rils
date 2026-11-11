//! Conversion stays lazy, including nested iterator and composed element outputs.
use super::Iter;
use crate::native::bridge::{NativeOutput, OutputContext, OutputPlan};

impl<T: NativeOutput> NativeOutput for Iter<T> {
    fn output_type() -> crate::Type {
        crate::Type::Named {
            name: "Iter".into(),
            arguments: vec![T::output_type()],
        }
    }
    fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
        let item = context.plan::<T>()?;
        let generator = context.generator_plan(Self::output_type(), T::output_type())?;
        Ok(OutputPlan::new(
            generator.layout().clone(),
            move |values: Self, _| {
                let item = item.retain()?;
                generator.encode(Box::new(values.map(move |value| item.encode(value))))
            },
        ))
    }
    fn register(context: &impl OutputContext) -> Result<(), String> {
        context.register_generator(&Self::output_type())?;
        context.register::<T>()
    }
}
