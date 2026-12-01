//! Comparison contracts shared by ordered standard-library types.

use rils_stdlib_macros::decl_rils;

pub mod context;
mod derive;
mod equality;
pub use equality::equal_storage;

/// The borrowed trait contract used by comparison expressions.
pub fn comparison_contract(
    operator: rils_syntax::ast::BinaryOp,
) -> Option<(&'static str, &'static str)> {
    match operator {
        rils_syntax::ast::BinaryOp::Equal => Some(("core::cmp::PartialEq", "eq")),
        rils_syntax::ast::BinaryOp::NotEqual => Some(("core::cmp::PartialEq", "ne")),
        rils_syntax::ast::BinaryOp::Less => Some(("core::cmp::PartialOrd", "lt")),
        rils_syntax::ast::BinaryOp::LessEqual => Some(("core::cmp::PartialOrd", "le")),
        rils_syntax::ast::BinaryOp::Greater => Some(("core::cmp::PartialOrd", "gt")),
        rils_syntax::ast::BinaryOp::GreaterEqual => Some(("core::cmp::PartialOrd", "ge")),
        _ => None,
    }
}

#[decl_rils(core::cmp)]
pub(crate) mod partial_eq {
    use rils_syntax::{ast::Stmt, parser::ParseError, quote::QuotedStatement};
    /// Equality comparison with an explicitly typed right operand.
    #[rils_trait]
    pub trait PartialEq<Rhs = Self>: ::core::cmp::PartialEq<Rhs> {
        /// Returns whether the values compare equal.
        #[rils_context(rils_stdlib::stdlib::comparison::context::eq)]
        fn eq(&self, other: &Rhs) -> bool;

        /// Returns whether the values compare unequal.
        #[rils_context(rils_stdlib::stdlib::comparison::context::ne)]
        fn ne(&self, other: &Rhs) -> bool {
            !<Self as core::cmp::PartialEq<Rhs>>::eq(self, other)
        }
    }

    #[rils_derive(PartialEq, fields(core::cmp::PartialEq))]
    fn derive_partial_eq(statement: &Stmt) -> Result<Option<QuotedStatement>, ParseError> {
        super::derive::expand(statement)
    }
}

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
    use super::{super::option::Option, super::option::Option::Some, Ordering};

    /// Values that may be compared, including incomparable pairs.
    #[rils_trait]
    #[allow(
        clippy::match_like_matches_macro,
        reason = "these default bodies are also emitted as Rils source, without Rust's matches! macro"
    )]
    pub trait PartialOrd<Rhs = Self>: ::core::cmp::PartialOrd<Rhs> + super::PartialEq<Rhs> {
        /// Compares two values, or returns None when they are incomparable.
        #[rils_context(rils_stdlib::stdlib::comparison::context::partial_cmp)]
        fn partial_cmp(&self, other: &Rhs) -> Option<Ordering>;

        /// Returns whether this value precedes the other.
        #[rils_context(rils_stdlib::stdlib::comparison::context::lt)]
        fn lt(&self, other: &Rhs) -> bool {
            match <Self as PartialOrd<Rhs>>::partial_cmp(self, other) {
                Some(Ordering::Less) => true,
                _ => false,
            }
        }

        /// Returns whether this value precedes or equals the other.
        #[rils_context(rils_stdlib::stdlib::comparison::context::le)]
        fn le(&self, other: &Rhs) -> bool {
            match <Self as PartialOrd<Rhs>>::partial_cmp(self, other) {
                Some(Ordering::Less) => true,
                Some(Ordering::Equal) => true,
                _ => false,
            }
        }

        /// Returns whether this value follows the other.
        #[rils_context(rils_stdlib::stdlib::comparison::context::gt)]
        fn gt(&self, other: &Rhs) -> bool {
            match <Self as PartialOrd<Rhs>>::partial_cmp(self, other) {
                Some(Ordering::Greater) => true,
                _ => false,
            }
        }

        /// Returns whether this value follows or equals the other.
        #[rils_context(rils_stdlib::stdlib::comparison::context::ge)]
        fn ge(&self, other: &Rhs) -> bool {
            match <Self as PartialOrd<Rhs>>::partial_cmp(self, other) {
                Some(Ordering::Greater) => true,
                Some(Ordering::Equal) => true,
                _ => false,
            }
        }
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
pub use partial_eq::PartialEq;
pub use partial_ord::PartialOrd;
