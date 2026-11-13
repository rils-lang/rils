use rils_stdlib_macros::decl_rils;

#[decl_rils(core::fixture)]
mod native {
    use super::super::{Adjust, Measure};

    #[rils_impl]
    impl<T: Measure> Adjust for T {
        type Output = i32;

        fn adjust(self) -> i32 {
            self.measure() + 1
        }
    }
}
