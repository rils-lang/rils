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

use crate::native::bridge::NativeInput;

impl<A: NativeInput, B: NativeInput> crate::native::bridge::NativeInput for (A, B) {
    fn input_type() -> crate::Type {
        crate::Type::Tuple(vec![A::input_type(), B::input_type()])
    }
    fn decode(
        mut value: rils_value::DynamicValue,
    ) -> std::result::Result<Self, std::string::String> {
        crate::native::bridge::check_input::<Self>(&value)?;
        Ok((
            A::decode(value.take_field(0)?)?,
            B::decode(value.take_field(1)?)?,
        ))
    }
}
