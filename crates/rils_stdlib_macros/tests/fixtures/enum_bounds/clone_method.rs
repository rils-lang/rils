mod native {
    #[rils_enum]
    pub enum Holder<T> { Item(T) }
    impl<T> Holder<T> {
        #[export_rils]
        pub fn copied(self) -> T where T: Clone {
            let Self::Item(value) = self;
            value.clone()
        }
    }
}
