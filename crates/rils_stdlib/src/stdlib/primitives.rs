//! Primitive trait implementations with explicit language-to-Rust mappings.

use rils_stdlib_macros::decl_rils;

#[decl_rils(core::primitive)]
mod mapped {
    /// The boolean primitive.
    #[rils_struct]
    #[rils_impl(Clone, Copy, Eq, PartialEq, PartialOrd, Ord, Hash)]
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[rils_primitive(bool, rils_stdlib::stdlib::primitives::Bool)]
    pub struct Bool(bool);

    #[rils_impl]
    impl Default for Bool {
        /// Returns false.
        fn default() -> Self {
            Self(bool::default())
        }
    }

    #[rils_impl]
    impl ::core::ops::Not for Bool {
        type Output = Self;
        /// Inverts this boolean.
        fn not(self) -> Self {
            Self(!self.0)
        }
    }

    #[rils_impl]
    impl ::core::ops::BitAnd for Bool {
        type Output = Self;
        /// Computes the bitwise AND of two booleans without short-circuiting.
        fn bitand(self, rhs: Self) -> Self {
            Self(self.0 & rhs.0)
        }
    }

    #[rils_impl]
    impl ::core::ops::BitOr for Bool {
        type Output = Self;
        /// Computes the bitwise OR of two booleans without short-circuiting.
        fn bitor(self, rhs: Self) -> Self {
            Self(self.0 | rhs.0)
        }
    }

    #[rils_impl]
    impl ::core::ops::BitXor for Bool {
        type Output = Self;
        /// Computes the bitwise XOR of two booleans.
        fn bitxor(self, rhs: Self) -> Self {
            Self(self.0 ^ rhs.0)
        }
    }

    /// A Unicode scalar value.
    #[rils_struct]
    #[rils_impl(Clone, Copy, Eq, PartialEq, PartialOrd, Ord, Hash)]
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[rils_primitive(char, rils_stdlib::stdlib::primitives::Char)]
    pub struct Char(char);

    #[rils_impl]
    impl Default for Char {
        /// Returns the null character.
        fn default() -> Self {
            Self(char::default())
        }
    }

    /// The unit primitive, representing an empty value.
    #[rils_struct]
    #[rils_impl(Clone, Copy, Eq, PartialEq, PartialOrd, Ord, Hash)]
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[rils_primitive((), rils_stdlib::stdlib::primitives::Unit)]
    pub struct Unit(());

    #[rils_impl]
    impl Default for Unit {
        /// Returns the unit value.
        fn default() -> Self {
            Self(())
        }
    }
}

pub use mapped::{Bool, Char, Unit};
