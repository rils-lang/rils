use rils_stdlib_macros::decl_rils;
#[decl_rils(core::fixture)]
mod native {
    #[rils_struct]
    pub struct Buffer<
        T,
        #[rils_storage(sequence, owning_fixture::Buffer, backend = rils_stdlib::storage::Contiguous)] S = Vec<T>,
    >(S, std::marker::PhantomData<T>);
    impl<T, S> Buffer<T, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }
    #[rils_impl]
    impl<T, S: IntoIterator> IntoIterator for Buffer<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;
        #[rils_associated(Traversal<T>)]
        type IntoIter = S::IntoIter;
        fn into_iter(self) -> Self::IntoIter {
            let mut cursor = self.0.into_iter();
            cursor.next();
            cursor
        }
    }
    #[rils_struct]
    pub struct Traversal<
        T,
        #[rils_storage(cursor(T), owning_fixture::fixture::Traversal)] S = std::vec::IntoIter<T>,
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
            self.0.next()
        }
    }
}
pub use native::{Buffer, Traversal};
