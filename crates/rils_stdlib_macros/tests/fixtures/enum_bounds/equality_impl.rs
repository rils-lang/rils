mod native {
    #[rils_enum]
    pub enum Holder<T> { Item(T) }
    impl<T: PartialEq> Holder<T> {
        #[export_rils]
        pub fn equal(self, other: T) -> bool {
            let Self::Item(value) = self;
            value == other
        }
    }
}
