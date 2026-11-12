//! Minimal backend for testing generated primitive calls against the real protocol.
use actual_stdlib::native::bridge::{
    NativeGenerator, NativeOutput, OutputContext, OutputPlan, OutputRef,
};
use rils_syntax::{FloatType, IntegerType, Type};
use rils_value::{DynamicLayout, DynamicValue};
use std::rc::Rc;

pub struct Context;
impl OutputContext for Context {
    fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        Ok(match ty {
            Type::Unit => DynamicLayout::of::<()>(ty.clone()),
            Type::Bool => DynamicLayout::of::<bool>(ty.clone()),
            Type::Char => DynamicLayout::of::<char>(ty.clone()),
            Type::Integer(IntegerType::I16) => DynamicLayout::of::<i16>(ty.clone()),
            Type::Integer(IntegerType::U16) => DynamicLayout::of::<u16>(ty.clone()),
            Type::Integer(IntegerType::U32) => DynamicLayout::of::<u32>(ty.clone()),
            Type::Integer(IntegerType::Usize) => DynamicLayout::of::<usize>(ty.clone()),
            Type::Float(FloatType::F32) => DynamicLayout::of::<f32>(ty.clone()),
            _ => return Err(format!("unexpected fixture type {ty}")),
        })
    }
    fn plan<T: NativeOutput>(&self) -> Result<OutputRef<T>, String> {
        let plan = T::prepare(self)?;
        actual_stdlib::native::bridge::check_type::<T>(plan.layout())?;
        Ok(plan.into())
    }
    fn generator_plan(&self, _: Type, _: Type) -> Result<OutputPlan<NativeGenerator>, String> {
        Err("fixture does not supply generators".into())
    }
}

pub fn encode<T: NativeOutput>(value: T) -> Result<DynamicValue, String> {
    Context.plan::<T>()?.encode(value)
}
