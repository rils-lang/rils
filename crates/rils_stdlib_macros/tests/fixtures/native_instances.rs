mod native {
    #[rils_struct]
    #[rils_native(instantiated, crate::Accumulator)]
    #[rils_instances(i16, u32)]
    #[rils_syntax(fixture, new)]
    pub struct Accumulator<T> { value: T }

    impl<T: RustOnly> Accumulator<T> {
        #[export_rils]
        pub fn new(value: T) -> Self { Self { value } }
        #[export_rils]
        pub fn read(&self) -> T { self.value }
        #[export_rils]
        pub fn advance(&mut self) -> Option<T> { Some(self.value) }
    }

    #[rils_impl]
    impl<T: Clone> Clone for Accumulator<T> {
        fn clone(&self) -> Self { Self { value: self.value.clone() } }
    }
}
