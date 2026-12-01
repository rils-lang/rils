mod native {
    #[rils_impl(Clone, Copy)]
    primitive_integer_family!(i16, u32);

    #[rils_impl]
    #[rils_instances(i16)]
    impl<TNum> ::core::ops::Neg for Number<TNum> {
        type Output = Self;
        fn neg(self) -> Self { Self(-self.0) }
    }
}
