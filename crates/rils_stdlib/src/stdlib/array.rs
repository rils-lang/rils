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

    #[rils_source_impl]
    impl<T, const N: usize> [T; N] {
        /// Borrows the entire array as a shared slice `&[T]`.
        fn as_slice(&self) -> &[T] {
            self
        }

        /// Mutably borrows the entire array as a slice `&mut [T]`.
        fn as_mut_slice(&mut self) -> &mut [T] {
            self
        }

        /// Returns a shared reference to the element at `index`, or `None` if out of bounds.
        fn get(&self, index: usize) -> core::option::Option<&T> {
            if index < self.len() {
                core::option::Option::Some(&self[index])
            } else {
                core::option::Option::None
            }
        }

        /// Returns a mutable reference to the element at `index`, or `None` if out of bounds.
        fn get_mut(&mut self, index: usize) -> core::option::Option<&mut T> {
            if index < self.len() {
                core::option::Option::Some(&mut self[index])
            } else {
                core::option::Option::None
            }
        }

        /// Returns a shared reference to the first element, or `None` if empty.
        fn first(&self) -> core::option::Option<&T> {
            if self.is_empty() {
                core::option::Option::None
            } else {
                core::option::Option::Some(&self[0usize])
            }
        }

        /// Returns a mutable reference to the first element, or `None` if empty.
        fn first_mut(&mut self) -> core::option::Option<&mut T> {
            if self.is_empty() {
                core::option::Option::None
            } else {
                core::option::Option::Some(&mut self[0usize])
            }
        }

        /// Returns a shared reference to the last element, or `None` if empty.
        fn last(&self) -> core::option::Option<&T> {
            let len = self.len();
            if len == 0usize {
                core::option::Option::None
            } else {
                core::option::Option::Some(&self[len - 1usize])
            }
        }

        /// Returns a mutable reference to the last element, or `None` if empty.
        fn last_mut(&mut self) -> core::option::Option<&mut T> {
            let len = self.len();
            if len == 0usize {
                core::option::Option::None
            } else {
                core::option::Option::Some(&mut self[len - 1usize])
            }
        }

        /// Returns a shared sub-slice for a half-open range, or `None` if out of bounds.
        fn subslice(&self, range: core::iter::Range<usize>) -> core::option::Option<&[T]> {
            self.as_slice().subslice(range)
        }

        /// Returns a mutable sub-slice for a half-open range, or `None` if out of bounds.
        fn subslice_mut(
            &mut self,
            range: core::iter::Range<usize>,
        ) -> core::option::Option<&mut [T]> {
            self.as_mut_slice().subslice_mut(range)
        }

        /// Returns the first element and the rest of the array as a slice, or `None` if empty.
        fn split_first(&self) -> core::option::Option<(&T, &[T])> {
            self.as_slice().split_first()
        }

        /// Returns the last element and all preceding elements as a slice, or `None` if empty.
        fn split_last(&self) -> core::option::Option<(&T, &[T])> {
            self.as_slice().split_last()
        }

        /// Divides the array into two slices at `mid`.
        fn split_at(&self, mid: usize) -> (&[T], &[T]) {
            self.as_slice().split_at(mid)
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Clone, const N: usize> [T; N] {
        /// Clones every element of the array into a new `Vec<T>`.
        fn to_vec(&self) -> core::collections::Vec<T> {
            let mut out = core::collections::Vec::with_capacity(self.len());
            let mut index = 0usize;
            while index < self.len() {
                out.push(core::clone::Clone::clone(&self[index]));
                index = index + 1usize;
            }
            out
        }
    }

    #[rils_source_impl]
    impl<const N: usize> [string; N] {
        /// Flattens a `[string; N]` into a single `string`, placing `separator` between elements.
        fn join(&self, separator: &str) -> string {
            let mut out = string::new();
            let mut index = 0usize;
            while index < self.len() {
                if index > 0usize {
                    out.push_str(separator);
                }
                out.push_str(&self[index]);
                index = index + 1usize;
            }
            out
        }
    }

    #[rils_source_impl]
    impl<const N: usize> [&str; N] {
        /// Flattens a `[&str; N]` into a single `string`, placing `separator` between elements.
        fn join(&self, separator: &str) -> string {
            let mut out = string::new();
            let mut index = 0usize;
            while index < self.len() {
                if index > 0usize {
                    out.push_str(separator);
                }
                out.push_str(self[index]);
                index = index + 1usize;
            }
            out
        }
    }

    #[rils_source_impl]
    impl<T, const N: usize> core::iter::IntoIterator for &[T; N] {
        type Item = &T;
        type IntoIter = core::iter::Iter<&T>;
        /// Borrows each element of the array as an iterator.
        fn into_iter(self) -> core::iter::Iter<&T> {
            self.iter()
        }
    }

    #[rils_source_impl]
    impl<T, const N: usize> core::iter::IntoIterator for &mut [T; N] {
        type Item = &mut T;
        type IntoIter = core::iter::Iter<&mut T>;
        /// Mutably borrows each element of the array as an iterator.
        fn into_iter(self) -> core::iter::Iter<&mut T> {
            self.iter_mut()
        }
    }
}

pub use native::Array;
