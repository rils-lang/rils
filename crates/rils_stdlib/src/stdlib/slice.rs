//! Unsized language slice targets, accessible only through lexical references.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::slice)]
mod native {
    /// An unsized sequence target accessed through a lexical reference.
    #[rils_struct]
    #[rils_target([T])]
    pub struct Slice<
        T,
        #[rils_storage(sequence, rils_stdlib::stdlib::slice::Slice, backend = rils_stdlib::storage::Contiguous)] S = std::vec::Vec<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> Slice<T, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceRead> Slice<T, S> {
        /// Returns the borrowed element count.
        #[export_rils]
        pub fn len(&self) -> usize {
            self.0.len()
        }

        /// Returns whether the borrowed slice has no elements.
        #[export_rils]
        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceIter> Slice<T, S> {
        /// Borrows each element without extending the owner's scope.
        #[export_rils]
        #[rils_return(Iter<&T>)]
        pub fn iter(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceIterMut> Slice<T, S> {
        /// Mutably borrows each element without extending the owner's scope.
        #[export_rils]
        #[rils_return(Iter<&mut T>)]
        pub fn iter_mut(&mut self) -> S::IterMutOutput<'_> {
            self.0.iter_mut()
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceSearch<T>> Slice<T, S> {
        /// Returns whether an equal element is present.
        #[export_rils]
        #[rils_where(T: core::cmp::PartialEq)]
        #[rils_sequence_context(rils_stdlib::storage::search_contains)]
        #[rils_return(bool)]
        pub fn contains(&self, value: &T) -> S::SearchOutput {
            self.0.contains(value)
        }
    }

    #[rils_impl]
    impl<T: PartialEq, S: PartialEq> PartialEq for Slice<T, S> {
        /// Compares borrowed elements in order.
        #[rils_sequence_context(rils_stdlib::stdlib::comparison::context::sequence_eq)]
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
}

pub use native::Slice;
