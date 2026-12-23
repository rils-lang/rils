//! Arithmetic trait declarations shared by Rils and Rust integrations.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::ops)]
mod native {
    /// The consuming `+` operator with a declared right operand and result.
    #[rils_trait]
    pub trait Add<Rhs = Self>: ::core::ops::Add<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `+`, consuming both operands.
        fn add(self, rhs: Rhs) -> <Self as Add<Rhs>>::Output;
    }
    /// The consuming `-` operator with a declared right operand and result.
    #[rils_trait]
    pub trait Sub<Rhs = Self>: ::core::ops::Sub<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `-`, consuming both operands.
        fn sub(self, rhs: Rhs) -> <Self as Sub<Rhs>>::Output;
    }
    /// The consuming `*` operator with a declared right operand and result.
    #[rils_trait]
    pub trait Mul<Rhs = Self>: ::core::ops::Mul<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `*`, consuming both operands.
        fn mul(self, rhs: Rhs) -> <Self as Mul<Rhs>>::Output;
    }
    /// The consuming `/` operator with a declared right operand and result.
    #[rils_trait]
    pub trait Div<Rhs = Self>: ::core::ops::Div<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `/`, consuming both operands.
        fn div(self, rhs: Rhs) -> <Self as Div<Rhs>>::Output;
    }
    /// The consuming `%` operator with a declared right operand and result.
    #[rils_trait]
    pub trait Rem<Rhs = Self>: ::core::ops::Rem<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `%`, consuming both operands.
        fn rem(self, rhs: Rhs) -> <Self as Rem<Rhs>>::Output;
    }
    /// The consuming `&` operator with a declared right operand and result.
    #[rils_trait]
    pub trait BitAnd<Rhs = Self>: ::core::ops::BitAnd<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `&`, consuming both operands.
        fn bitand(self, rhs: Rhs) -> <Self as BitAnd<Rhs>>::Output;
    }
    /// The consuming `|` operator with a declared right operand and result.
    #[rils_trait]
    pub trait BitOr<Rhs = Self>: ::core::ops::BitOr<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `|`, consuming both operands.
        fn bitor(self, rhs: Rhs) -> <Self as BitOr<Rhs>>::Output;
    }
    /// The consuming `^` operator with a declared right operand and result.
    #[rils_trait]
    pub trait BitXor<Rhs = Self>: ::core::ops::BitXor<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `^`, consuming both operands.
        fn bitxor(self, rhs: Rhs) -> <Self as BitXor<Rhs>>::Output;
    }
    /// The consuming `<<` operator with a declared right operand and result.
    #[rils_trait]
    pub trait Shl<Rhs = Self>: ::core::ops::Shl<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `<<`, consuming both operands.
        fn shl(self, rhs: Rhs) -> <Self as Shl<Rhs>>::Output;
    }
    /// The consuming `>>` operator with a declared right operand and result.
    #[rils_trait]
    pub trait Shr<Rhs = Self>: ::core::ops::Shr<Rhs> {
        /// The result of the operation.
        type Output;
        /// Applies `>>`, consuming both operands.
        fn shr(self, rhs: Rhs) -> <Self as Shr<Rhs>>::Output;
    }
}

pub use native::Add as RilsAdd;
pub use native::BitAnd as RilsBitAnd;
pub use native::BitOr as RilsBitOr;
pub use native::BitXor as RilsBitXor;
pub use native::Div as RilsDiv;
pub use native::Mul as RilsMul;
pub use native::Rem as RilsRem;
pub use native::Shl as RilsShl;
pub use native::Shr as RilsShr;
pub use native::Sub as RilsSub;

/// The declaration contract for an overloadable binary expression.
pub fn binary_contract(
    operator: rils_syntax::ast::BinaryOp,
) -> Option<(&'static str, &'static str)> {
    match operator {
        rils_syntax::ast::BinaryOp::Add => Some(("Add", "add")),
        rils_syntax::ast::BinaryOp::Subtract => Some(("Sub", "sub")),
        rils_syntax::ast::BinaryOp::Multiply => Some(("Mul", "mul")),
        rils_syntax::ast::BinaryOp::Divide => Some(("Div", "div")),
        rils_syntax::ast::BinaryOp::Remainder => Some(("Rem", "rem")),
        rils_syntax::ast::BinaryOp::BitAnd => Some(("BitAnd", "bitand")),
        rils_syntax::ast::BinaryOp::BitOr => Some(("BitOr", "bitor")),
        rils_syntax::ast::BinaryOp::BitXor => Some(("BitXor", "bitxor")),
        rils_syntax::ast::BinaryOp::ShiftLeft => Some(("Shl", "shl")),
        rils_syntax::ast::BinaryOp::ShiftRight => Some(("Shr", "shr")),
        _ => None,
    }
}
