#[macro_use]
mod catalog;
mod convert;
mod entries;
mod imports;
mod modules;
pub mod native_definitions;
mod numeric;

pub use catalog::*;
pub use convert::*;
pub use entries::*;
pub use imports::*;
pub use modules::builtin_module_documentation;
pub use numeric::*;
pub use rils_stdlib::NATIVE_DERIVES;
pub use rils_stdlib::stdlib::fmt::capabilities as format_capabilities;
pub use rils_stdlib::stdlib::ops::{CallableTraitKind, callable_trait_kind};
pub use rils_stdlib::stdlib::structural::structural_trait_requirements;
pub use rils_stdlib::storage::SumBranch;

#[doc(hidden)]
pub use rils_stdlib_macros::type_pattern as __type_pattern;

/// Converts Rust-style type syntax into a static [`TypePattern`].
#[macro_export]
macro_rules! type_pattern {
    ($($ty:tt)+) => {{
        use $crate::TypePattern;
        $crate::__type_pattern!($($ty)+)
    }};
}
