#[decl_rils(core::fixture)]
mod native {
    #[rils_struct]
    pub struct Traversal<
        T,
        #[rils_storage(cursor(T), cursor_fixture::Traversal)] S = std::vec::IntoIter<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> Traversal<T, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }

    #[rils_impl]
    impl<T, S: std::iter::Iterator> std::iter::Iterator for Traversal<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;
        fn next(&mut self) -> Option<Self::Item> {
            self.0.nth(1)
        }
    }

    #[rils_struct]
    pub struct Entries<
        A,
        B,
        #[rils_storage(cursor((B, A)), cursor_fixture::Entries)] S = std::vec::IntoIter<(B, A)>,
    >(S, std::marker::PhantomData<(A, B)>);

    impl<A, B, S> Entries<A, B, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }

    #[rils_impl]
    impl<A, B, S: std::iter::Iterator> std::iter::Iterator for Entries<A, B, S> {
        #[rils_associated((B, A))]
        type Item = S::Item;
        fn next(&mut self) -> Option<Self::Item> {
            self.0.next()
        }
    }
}
