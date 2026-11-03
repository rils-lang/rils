//! Consuming unary operator contracts shared by declarations and execution.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::ops)]
mod native {
    /// The consuming unary `-` operator.
    #[rils_trait]
    pub trait Neg: ::core::ops::Neg {
        /// The result of negation.
        type Output;
        /// Negates the operand, consuming it.
        fn neg(self) -> <Self as Neg>::Output;
    }

    /// The consuming `!` operator: logical or bitwise inversion.
    #[rils_trait]
    pub trait Not: ::core::ops::Not {
        /// The result of inversion.
        type Output;
        /// Inverts the operand, consuming it.
        fn not(self) -> <Self as Not>::Output;
    }
}

pub use native::{Neg as RilsNeg, Not as RilsNot};

/// The declaration contract for an overloadable unary expression.
pub fn unary_contract(operator: rils_syntax::ast::UnaryOp) -> Option<(&'static str, &'static str)> {
    match operator {
        rils_syntax::ast::UnaryOp::Negate => Some(("core::ops::Neg", "neg")),
        rils_syntax::ast::UnaryOp::Not => Some(("core::ops::Not", "not")),
        _ => None,
    }
}
