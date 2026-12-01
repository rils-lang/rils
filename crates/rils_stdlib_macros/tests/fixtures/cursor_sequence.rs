#[decl_rils(core::fixture)]
mod native {
    #[rils_struct]
    pub struct StreamSource<
        T,
        #[rils_storage(sequence, cursor_fixture::StreamSource, backend = rils_stdlib::storage::Contiguous)] S = Vec<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S: rils_stdlib::storage::SequenceIter> StreamSource<T, S> {
        #[export_rils]
        #[rils_return(Traversal<&T>)]
        pub fn walk(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
    }

    #[rils_impl]
    impl<T, S: rils_stdlib::storage::SequenceIntoIter> IntoIterator for StreamSource<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;
        #[rils_associated(Traversal<T>)]
        type IntoIter = S::IntoIter;

        fn into_iter(self) -> Self::IntoIter {
            self.0.into_iter()
        }
    }

    #[rils_struct]
    pub struct PairSource<
        K,
        V,
        #[rils_storage(sequence((K, V)), cursor_fixture::PairSource, backend = rils_stdlib::storage::Contiguous)] S = Vec<(K, V)>,
    >(S, std::marker::PhantomData<(K, V)>);

    impl<K, V, S: rils_stdlib::storage::SequenceIter> PairSource<K, V, S> {
        #[export_rils]
        #[rils_return(Entries<&K, &V>)]
        pub fn reversed_entries(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
    }
}
