//! Tuple output conversion composes declaration-owned child plans.
use crate::native::bridge::{NativeOutput, OutputContext, OutputPlan};

impl<A: NativeOutput, B: NativeOutput> NativeOutput for (A, B) {
    fn register(context: &impl OutputContext) -> Result<(), String> {
        context.register::<A>()?;
        context.register::<B>()
    }
    fn output_type() -> crate::Type {
        crate::Type::Tuple(vec![A::output_type(), B::output_type()])
    }
    fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
        let first = context.plan::<A>()?;
        let second = context.plan::<B>()?;
        let layout = context.layout(&Self::output_type())?;
        Ok(OutputPlan::new(layout, move |(a, b), layout| {
            rils_value::DynamicValue::record(layout, vec![first.encode(a)?, second.encode(b)?])
        }))
    }
}
