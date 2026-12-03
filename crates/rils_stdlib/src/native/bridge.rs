//! Rust call boundaries. Layouts come from the execution backend; conversions
//! and the functions they call belong to the standard-library declarations.
use rils_syntax::Type;
pub use rils_value::{DynamicLayout, DynamicValue, DynamicValueRef};

use crate::host_value::RilsHostType;

mod output;
pub use output::{NativeGenerator, OutputContext, OutputPlan, OutputPlans, OutputRef};
mod bound;
pub use bound::{
    BoundBorrow, BoundContext, BoundNative, BoundPlan, BoundPlans, BoundRoundTrip, EnumShape,
    bind_parameters,
};

/// Consume a checked Rils layout into its declaration's Rust representation.
/// This never implies Clone, nor that Rust and Rils aggregate layouts coincide.
pub trait NativeInput: Sized + 'static {
    fn input_type() -> Type;
    fn decode(value: DynamicValue) -> Result<Self, String>;
}

pub fn check_input<T: NativeInput>(value: &DynamicValue) -> Result<(), String> {
    if value.descriptor().rils_type() != &T::input_type() {
        return Err(format!(
            "native input expects {}, found {}",
            T::input_type(),
            value.descriptor().rils_type()
        ));
    }
    if value.view().is_partially_moved()? || value.has_active_references()? {
        return Err("cannot consume a partially moved or referenced native input".into());
    }
    Ok(())
}

/// Validate declaration-order fields before any ownership is transferred.
pub fn check_input_fields(value: &DynamicValue, expected: &[(&str, Type)]) -> Result<(), String> {
    let actual = value
        .descriptor()
        .record_fields()
        .ok_or("native input requires record storage")?;
    if actual.len() != expected.len()
        || actual
            .iter()
            .zip(expected)
            .any(|(actual, (name, ty))| actual.name() != *name || actual.layout().rils_type() != ty)
    {
        return Err("native input fields differ from the declaration".into());
    }
    Ok(())
}

pub trait NativeOutput: Sized + 'static {
    fn output_type() -> Type;
    /// Register indirect native layouts before any recursive layout snapshot is made.
    fn register(_context: &impl OutputContext) -> Result<(), String> {
        Ok(())
    }
    fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String>;
}

/// Owned parameters move; shared parameters keep a checked borrow for the call.
pub trait NativeBridge {
    type Value: std::fmt::Display;

    fn input<T: NativeInput>(&self, value: Self::Value) -> Result<T, String>;
    fn with_ref<T: RilsHostType + ?Sized, R>(
        &self,
        value: &Self::Value,
        call: impl FnOnce(&T) -> R,
    ) -> Result<R, String>;
    fn output<T: NativeOutput>(&self, value: T) -> Result<Self::Value, String>;
}

pub fn check_type<T: NativeOutput>(layout: &DynamicLayout) -> Result<(), String> {
    if layout.rils_type() == &T::output_type() {
        Ok(())
    } else {
        Err(format!(
            "native output expects {}, found {}",
            T::output_type(),
            layout.rils_type()
        ))
    }
}
