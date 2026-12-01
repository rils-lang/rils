mod declarations {
    #[rils_impl]
    impl<I: Iterator> IntoIterator for I {
        type Item = <I as Iterator>::Item;
        type IntoIter = I;

        fn into_iter(self) -> I {
            self
        }
    }
}
