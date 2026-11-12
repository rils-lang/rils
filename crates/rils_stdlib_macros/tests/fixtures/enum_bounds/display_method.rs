mod native {
    #[rils_enum]
    pub enum Holder<T> { Item(T), Empty }
    impl<T> Holder<T> {
        #[export_rils]
        pub fn text(self) -> String where T: std::fmt::Display {
            match self {
                Self::Item(value) => value.to_string(),
                Self::Empty => panic!("empty"),
            }
        }
    }
}
