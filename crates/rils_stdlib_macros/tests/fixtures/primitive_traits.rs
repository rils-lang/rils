pub trait Factory {
    fn make(count: u16) -> Self;
    fn repack(other: Self) -> Self;
}

pub trait Accumulate {
    type Output;
    fn accumulate(self, rhs: Self) -> Self;
}

#[macro_use]
pub mod integer {
    use rils_stdlib_macros::decl_rils;

    #[decl_rils(core::integer)]
    mod native {
        use ::core::ops::Neg;
        #[rils_impl(Clone, Copy)]
        primitive_integer_family!(i16, u32);

        #[rils_impl]
        impl<TNum: Default> Default for Number<TNum> {
            fn default() -> Self {
                Self(7)
            }
        }

        #[rils_impl]
        #[rils_instances(i16)]
        impl<TNum> rils_stdlib::fixture::Factory for Number<TNum> {
            fn make(count: u16) -> Self {
                Self(count as TNum + 1)
            }

            fn repack(other: Self) -> Self {
                Self(other.0 + 2)
            }
        }

        #[rils_impl]
        #[rils_instances(u32)]
        impl<TNum> rils_stdlib::fixture::Factory for Number<TNum> {
            fn make(count: u16) -> Self {
                Self(count as TNum + 1)
            }
            fn repack(other: Self) -> Self {
                Self(other.0 + 2)
            }
        }

        #[rils_impl]
        #[rils_instances(i16)]
        impl<TNum: Neg> ::core::ops::Neg for Number<TNum> {
            type Output = Self;
            fn neg(self) -> Self {
                Self(-self.0)
            }
        }

        #[rils_impl]
        impl<TNum> rils_stdlib::fixture::Accumulate for Number<TNum> {
            type Output = Self;
            fn accumulate(self, rhs: Self) -> Self {
                match self.0.checked_add(rhs.0) {
                    Some(value) => Self(value),
                    None => panic!("fixture overflow"),
                }
            }
        }

        impl<TNum> Number<TNum> {
            #[export_rils]
            pub fn make(count: u16) -> Self {
                Self(count as TNum + 100)
            }

            #[export_rils]
            pub fn wrapping_add(self, other: Self) -> Self {
                Self(self.0.wrapping_add(other.0))
            }
        }
    }

    pub use native::Number;
}

#[macro_use]
pub mod float {
    use rils_stdlib_macros::decl_rils;

    #[decl_rils(core::float)]
    mod native {
        #[rils_impl(Clone, Copy)]
        primitive_float_family!(f32);

        #[rils_impl]
        impl<TNum> Default for Number<TNum>
        where
            TNum: Default,
        {
            fn default() -> Self {
                Self(2.5)
            }
        }

        impl<TNum> Number<TNum> {
            #[export_rils]
            pub fn abs(self) -> Self {
                Self(self.0.abs())
            }
        }
    }

    pub use native::Number;
}
