//! Registration protocol shared by standard-library definitions and runtimes.

/// Compact handle identifying a resolved target-platform layout inside a linked VM `LayoutTable`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayoutId(pub u32);

mod comparison;
mod context;
mod equality;
mod format;
mod hash;
mod instance;
mod opaque;
mod raw;
mod registry;

pub use comparison::ComparisonRegistration;
pub use context::{NativeCallContext, NativeRead};
pub use equality::{EqualChildren, EqualityRegistration, ViewEquality};
pub use format::{
    FormatCapability, FormatChild, FormatRegistration, LeafFormatPolicy, NativeFormat,
};
pub use hash::HashRegistration;
pub use instance::NativeInstance;
pub use opaque::OpaqueNative;
pub use raw::{
    RawCursorVTable, RawLayoutView, RawNativeError, RawNativeFn, RawSlot, RawVecElemReader,
    RawVecElemRefReader, RawVecElemWriter, RawVmContext,
};
pub use registry::{
    ElementRegistration, LayoutContext, LayoutFactory, LayoutRegistration, NativeRegistry,
};
pub use rils_syntax::format::FormatSpec;
