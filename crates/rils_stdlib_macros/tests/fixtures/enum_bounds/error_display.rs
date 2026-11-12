mod native {
    #[rils_enum]
    pub enum Holder<T> { Item(T) }
    impl<T> Holder<T> {
        #[export_rils]
        pub fn fail(self) -> i32 where T: std::fmt::Display {
            match self { Self::Item(value) => panic!("failed: {value}") }
        }
    }
}
