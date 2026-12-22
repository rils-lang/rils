//! Unsized language slice targets, accessible only through lexical references.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::slice)]
mod native {
    use super::super::range::Range;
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

        /// Returns a shared sub-slice for a half-open element range.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_sequence_context(rils_stdlib::stdlib::slice::context::slice)]
        #[rils_return(&[T])]
        pub fn slice(&self, _range: Range<usize>) -> &[T] {
            unreachable!("handled by sequence context")
        }

        /// Returns a mutable sub-slice for a half-open element range.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_sequence_context(rils_stdlib::stdlib::slice::context::slice_mut)]
        #[rils_return(&mut [T])]
        pub fn slice_mut(&mut self, _range: Range<usize>) -> &mut [T] {
            unreachable!("handled by sequence context")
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

    #[rils_source_impl]
    impl<T> [T] {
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
            let start = range.current();
            let end = range.end();
            if start <= end && end <= self.len() {
                core::option::Option::Some(&self[start..end])
            } else {
                core::option::Option::None
            }
        }

        /// Returns a mutable sub-slice for a half-open range, or `None` if out of bounds.
        fn subslice_mut(
            &mut self,
            range: core::iter::Range<usize>,
        ) -> core::option::Option<&mut [T]> {
            let start = range.current();
            let end = range.end();
            if start <= end && end <= self.len() {
                core::option::Option::Some(&mut self[start..end])
            } else {
                core::option::Option::None
            }
        }

        /// Returns the first element and the rest of the slice, or `None` if empty.
        fn split_first(&self) -> core::option::Option<(&T, &[T])> {
            let len = self.len();
            if len == 0usize {
                core::option::Option::None
            } else {
                core::option::Option::Some((&self[0usize], &self[1usize..len]))
            }
        }

        /// Returns the last element and all preceding elements, or `None` if empty.
        fn split_last(&self) -> core::option::Option<(&T, &[T])> {
            let len = self.len();
            if len == 0usize {
                core::option::Option::None
            } else {
                core::option::Option::Some((&self[len - 1usize], &self[0usize..len - 1usize]))
            }
        }

        /// Divides one slice into two at an index, returning `(&self[0..mid], &self[mid..len])`.
        fn split_at(&self, mid: usize) -> (&[T], &[T]) {
            let len = self.len();
            (&self[0usize..mid], &self[mid..len])
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Clone> [T] {
        /// Clones every element of the slice into a new `Vec<T>`.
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
    impl [string] {
        /// Flattens a `[string]` slice into a single `string`, placing `separator` between elements.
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
    impl [&str] {
        /// Flattens a `[&str]` slice into a single `string`, placing `separator` between elements.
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
    impl<T> core::iter::IntoIterator for &[T] {
        type Item = &T;
        type IntoIter = core::iter::Iter<&T>;
        /// Borrows each element of the slice as an iterator.
        fn into_iter(self) -> core::iter::Iter<&T> {
            self.iter()
        }
    }

    #[rils_source_impl]
    impl<T> core::iter::IntoIterator for &mut [T] {
        type Item = &mut T;
        type IntoIter = core::iter::Iter<&mut T>;
        /// Mutably borrows each element of the slice as an iterator.
        fn into_iter(self) -> core::iter::Iter<&mut T> {
            self.iter_mut()
        }
    }
}

pub mod context;
pub use native::Slice;
