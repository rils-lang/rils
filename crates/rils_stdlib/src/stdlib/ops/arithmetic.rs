//! Operator trait declarations shared by Rils and Rust integrations.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::ops)]
mod native {
    /// Addition with an explicitly declared right operand and result type.
    #[rils_trait]
    pub trait Add<Rhs = Self>: ::core::ops::Add<Rhs> {
        /// The result of addition.
        type Output;

        /// Adds the right operand, consuming both arguments.
        fn add(self, rhs: Rhs) -> <Self as Add<Rhs>>::Output;
    }
}

pub use native::Add as RilsAdd;

/// The trait contract corresponding to an overloadable binary expression.
pub fn binary_contract(
    operator: rils_syntax::ast::BinaryOp,
) -> Option<(&'static str, &'static str)> {
    match operator {
        rils_syntax::ast::BinaryOp::Add => Some(("Add", "add")),
        _ => None,
    }
}
