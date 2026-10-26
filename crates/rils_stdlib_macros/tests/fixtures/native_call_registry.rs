#[decl_rils(core::fixture)]
mod native {
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::fixture::Parcel)]
    pub struct Parcel<T>(std::boxed::Box<T>);

    impl<T> Parcel<T> {
        #[export_rils]
        pub fn pack(value: T) -> Self {
            Self(std::boxed::Box::new(value))
        }

        #[export_rils]
        pub fn extract(self) -> T {
            *self.0
        }

        #[export_rils]
        pub fn count(&self) -> usize {
            1
        }

        #[export_rils]
        pub fn next(&self) -> usize {
            2
        }
    }

    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::fixture::Empty)]
    pub struct Empty;

    impl Empty {
        #[export_rils]
        pub fn make() -> Self {
            Self
        }
    }

    #[rils_fn]
    pub fn inspect<T, F>(value: T, mut callback: F) -> T
    where
        F: FnMut(T) -> T,
    {
        callback(value)
    }

    struct Helper;
    impl Helper {
        pub fn hidden(&self) -> bool {
            true
        }
    }
}

#[decl_rils(core::fixture_traits)]
mod traits {
    #[rils_trait]
    pub trait Marker: ::core::clone::Clone {}
}

#[decl_rils(core::integer)]
mod primitives {
    primitive_integer_family!(i16, u32);

    impl<TNum> Number<TNum> {
        #[export_rils]
        pub fn wrapping_add(self, other: Self) -> Self {
            Self(self.0.wrapping_add(other.0))
        }
    }

    #[rils_impl]
    impl<TNum: Default> Default for Number<TNum> {
        fn default() -> Self {
            Self(TNum::default())
        }
    }
}

#[decl_rils(core::float)]
mod floats {
    primitive_float_family!(f32);

    impl<TNum> Number<TNum> {
        #[export_rils]
        pub fn abs(self) -> Self {
            Self(self.0.abs())
        }
    }

    #[rils_impl]
    impl<TNum: Default> Default for Number<TNum> {
        fn default() -> Self {
            Self(TNum::default())
        }
    }
}
