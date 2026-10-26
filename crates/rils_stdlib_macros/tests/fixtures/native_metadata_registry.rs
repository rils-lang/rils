rils_stdlib_macros::native_metadata_registry! {
    core::fixture;
    #[decl_rils(core::fixture)]
    mod declarations {
        #[rils_struct]
        pub struct Packet { pub value: i32 }

        impl Packet {
            #[export_rils]
            pub fn value(&self) -> i32 { self.value }
        }

        #[rils_enum]
        pub enum Status { Ready, Pending }

        #[rils_trait]
        pub trait Inspect {
            fn inspect(&self) -> bool;
        }

        #[rils_fn]
        pub fn twice(value: i32) -> i32 { value + value }

        pub struct Hidden;
        pub trait HiddenTrait {}
        pub enum HiddenEnum { Value }
        pub fn hidden() {}
    }

    core::integer;
    #[decl_rils(core::integer)]
    mod numbers {
        primitive_integer_family!(i16, u32);
        impl<TNum> Number<TNum> {
            #[export_rils]
            pub fn wrapping_add(self, other: Self) -> Self {
                Self(self.0.wrapping_add(other.0))
            }
        }
    }

    core::float;
    #[decl_rils(core::float)]
    mod floats {
        primitive_float_family!(f32);
        impl<TNum> Number<TNum> {
            #[export_rils]
            pub fn abs(self) -> Self { Self(self.0.abs()) }
        }
    }
}
