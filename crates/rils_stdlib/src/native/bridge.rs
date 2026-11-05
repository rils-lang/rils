//! Rust call boundaries. Layouts come from the execution backend; conversions
//! and the functions they call belong to the standard-library declarations.
use std::rc::Rc;

use rils_syntax::Type;
pub use rils_value::{DynamicLayout, DynamicValue};

use crate::host_value::RilsHostType;

pub trait NativeOutput: Sized {
    fn output_type() -> Type;
    fn into_native(self, layout: Rc<DynamicLayout>) -> Result<DynamicValue, String>;
}

/// The borrowed host ABI converts inputs at the Rust boundary. This does not
/// grant scripts an implicit Clone operation on their owned arguments.
pub trait NativeBridge {
    type Value: std::fmt::Display;

    fn input<T: RilsHostType + Clone>(&self, value: &Self::Value) -> Result<T, String>;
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
