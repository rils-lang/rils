//! Fixed-size language arrays; storage and const lengths come from the language layout.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::array)]
mod native {
    /// Fixed-length owned storage with declaration-bound element and length parameters.
    #[rils_struct]
    #[rils_target([T; N])]
    pub struct Array<
        T,
        #[rils_storage(sequence, rils_stdlib::stdlib::array::Array, backend = rils_stdlib::storage::Contiguous)] S = std::vec::Vec<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> Array<T, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceRead> Array<T, S> {
        /// Returns the fixed element count.
        #[export_rils]
        pub fn len(&self) -> usize {
            self.0.len()
        }

        /// Returns whether the array has zero elements.
        #[export_rils]
        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceIter> Array<T, S> {
        /// Borrows each array element within the owner's scope.
        #[export_rils]
        #[rils_return(Iter<&T>)]
        pub fn iter(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceIterMut> Array<T, S> {
        /// Mutably borrows each array element within the owner's scope.
        #[export_rils]
        #[rils_return(Iter<&mut T>)]
        pub fn iter_mut(&mut self) -> S::IterMutOutput<'_> {
            self.0.iter_mut()
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceSearch<T>> Array<T, S> {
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
    impl<T: PartialEq, S: PartialEq> PartialEq for Array<T, S> {
        /// Compares array elements in order.
        #[rils_sequence_context(rils_stdlib::stdlib::comparison::context::sequence_eq)]
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }

    #[rils_impl]
    impl<T, S: rils_stdlib::storage::SequenceIntoIter> IntoIterator for Array<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;
        #[rils_associated(Iter<T>)]
        type IntoIter = S::IntoIter;
        /// Moves the array elements into an iterator.
        fn into_iter(self) -> Self::IntoIter {
            self.0.into_iter()
        }
    }
}

pub use native::Array;
