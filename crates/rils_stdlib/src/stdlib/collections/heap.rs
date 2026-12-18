//! Max-priority queue methods over a replaceable storage backend.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::collections)]
mod native {
    /// An owned max-priority queue.
    #[rils_struct]
    pub struct BinaryHeap<
        T,
        #[rils_storage(sequence, rils_stdlib::stdlib::collections::BinaryHeap, backend = rils_stdlib::storage::Contiguous)] S = std::collections::BinaryHeap<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> BinaryHeap<T, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
        pub fn into_storage(self) -> S {
            self.0
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceRead> BinaryHeap<T, S> {
        /// Returns the number of elements.
        #[export_rils]
        pub fn len(&self) -> usize {
            self.0.len()
        }
        /// Returns whether the queue is empty.
        #[export_rils]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }
    }
    #[rils_where(T: Ord)]
    impl<T, S: rils_stdlib::storage::SequenceHeap<T>> BinaryHeap<T, S> {
        /// Inserts an element using its total order.
        #[export_rils]
        #[rils_sequence_context(rils_stdlib::storage::ordered::heap_push)]
        #[rils_return(())]
        pub fn push(&mut self, value: T) -> S::WriteOutput {
            self.0.push(value)
        }
        /// Removes and returns the greatest element.
        #[export_rils]
        #[rils_sequence_context(rils_stdlib::storage::ordered::heap_pop)]
        #[rils_return(Option<T>)]
        pub fn pop(&mut self) -> S::PopOutput {
            self.0.pop()
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceClone> BinaryHeap<T, S> {
        /// Explicitly clones the highest-priority element.
        #[export_rils]
        #[rils_where(T: Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::heap_peek_cloned)]
        #[rils_return(Option<T>)]
        pub fn peek_cloned(&self) -> S::CloneOutput {
            self.0.front_cloned()
        }
    }
    #[rils_source_impl]
    impl<T> BinaryHeap<T> {
        /// Borrows the highest-priority element without removing it.
        fn peek(&self) -> core::option::Option<&T> {
            let mut it = self.iter();
            it.next()
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceClear> BinaryHeap<T, S> {
        /// Removes all elements.
        #[export_rils]
        #[rils_return(())]
        pub fn clear(&mut self) -> S::ClearOutput {
            self.0.clear()
        }
    }
    impl<T, S> BinaryHeap<T, S> {
        /// Retains only the elements specified by the predicate and restores max-heap order.
        #[export_rils]
        #[rils_where(T: Ord, F: core::ops::FnMut<(&T,), bool>)]
        #[rils_sequence_context(rils_stdlib::storage::retain::heap_retain)]
        #[rils_return(())]
        pub fn retain<F>(&mut self, predicate: F) -> S::RetainOutput
        where
            S: rils_stdlib::storage::SequenceRetain<F>,
        {
            self.0.retain(predicate)
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceIter> BinaryHeap<T, S> {
        /// Borrows each element in storage order without consuming the heap.
        #[export_rils]
        #[rils_return(Iter<&T>)]
        pub fn iter(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
    }
    #[rils_impl]
    impl<T, S: rils_stdlib::storage::SequenceIntoIter> IntoIterator for BinaryHeap<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;
        #[rils_associated(BinaryHeapIntoIter<T>)]
        type IntoIter = S::IntoIter;
        /// Consumes the heap in its storage order.
        fn into_iter(self) -> Self::IntoIter {
            self.0.into_iter()
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceNew> BinaryHeap<T, S> {
        /// Creates an empty max-priority queue.
        #[export_rils]
        pub fn new() -> Self {
            Self::with_storage(S::new())
        }
    }
    #[rils_impl]
    impl<T, S: rils_stdlib::storage::SequenceNew> Default for BinaryHeap<T, S> {
        /// Creates an empty collection without constructing any elements.
        fn default() -> Self {
            Self::new()
        }
    }
    #[rils_impl]
    impl<T: Clone, S: Clone> Clone for BinaryHeap<T, S> {
        /// Clones every element into a new BinaryHeap.
        #[rils_context(rils_stdlib::stdlib::clone::context::clone)]
        fn clone(&self) -> Self {
            Self::with_storage(self.0.clone())
        }
    }

    #[rils_source_impl]
    impl<T> core::iter::IntoIterator for &core::collections::BinaryHeap<T> {
        type Item = &T;
        type IntoIter = core::iter::Iter<&T>;
        /// Borrows each element of the heap as an iterator.
        fn into_iter(self) -> core::iter::Iter<&T> {
            self.iter()
        }
    }
}
pub use native::BinaryHeap;

pub const NATIVE_FORMAT_BINARYHEAP: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| binary_heap_layout::matches(layout.rils_type()) && layout.is_sequence(),
        super::format::format_list_view,
    )
    .with_capability(|ty, kind| {
        use rils_syntax::{Type, format::FormatKind};
        match ty {
            Type::Named { name, arguments }
                if name == "BinaryHeap" && arguments.len() == 1 && kind == FormatKind::Debug =>
            {
                Some(arguments.clone())
            }
            _ => None,
        }
    });
