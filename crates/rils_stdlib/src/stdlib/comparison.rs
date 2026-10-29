//! Comparison contracts shared by ordered standard-library types.

use rils_stdlib_macros::decl_rils;

pub mod context;

#[decl_rils(core::cmp)]
mod ordering {
    /// The result of a total or successful partial comparison.
    #[rils_enum]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Ordering {
        /// The left value precedes the right value.
        Less,
        /// Both values compare equal.
        Equal,
        /// The left value follows the right value.
        Greater,
    }
}

#[decl_rils(core::cmp)]
mod partial_ord {
    #[allow(unused_imports)]
    use super::{super::option::Option, Ordering};

    /// Values that may be compared, including incomparable pairs.
    #[rils_trait]
    pub trait PartialOrd: ::core::cmp::PartialOrd {
        /// Compares two values, or returns None when they are incomparable.
        #[rils_context(rils_stdlib::stdlib::comparison::context::partial_cmp)]
        fn partial_cmp(&self, other: &Self) -> Option<Ordering>;
    }
}

#[decl_rils(core::cmp)]
mod ord {
    #[allow(unused_imports)]
    use super::Ordering;

    /// Values with a total order consistent with equality.
    #[rils_trait]
    pub trait Ord: ::core::cmp::Ord + super::PartialOrd + super::super::traits::Eq {
        /// Compares two values in their declared total order.
        #[rils_context(rils_stdlib::stdlib::comparison::context::cmp)]
        fn cmp(&self, other: &Self) -> Ordering;
    }
}

pub use ord::Ord;
pub use ordering::Ordering;
pub use partial_ord::PartialOrd;
