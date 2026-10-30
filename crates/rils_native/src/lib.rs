//! Registration protocol shared by standard-library definitions and runtimes.

mod comparison;
mod context;
mod equality;
mod format;
mod hash;
mod opaque;
mod registry;

pub use comparison::ComparisonRegistration;
pub use context::{NativeCallContext, NativeRead};
pub use equality::{EqualChildren, EqualityRegistration, ViewEquality};
pub use format::{
    FormatCapability, FormatChild, FormatRegistration, LeafFormatPolicy, NativeFormat,
};
pub use hash::HashRegistration;
pub use opaque::OpaqueNative;
pub use registry::{ElementRegistration, LayoutRegistration, LayoutResolver, NativeRegistry};
