//! Native collection operations.

use rils_stdlib_macros::decl_rils;

pub mod btree_map;
pub mod btree_set;
pub mod deque;
pub(super) mod equality;
pub(super) mod format;
pub mod hash;
pub mod hash_map;
pub mod hash_set;
pub mod heap;
pub mod vector;
pub use deque::{VecDeque, vec_deque_layout};
pub use heap::{BinaryHeap, binary_heap_layout};

#[decl_rils(core::collections)]
mod native {
    /// An owning iterator over queue elements.
    #[rils_struct]
    pub struct VecDequeIntoIter<
        T,
        #[rils_storage(cursor(T), rils_stdlib::stdlib::collections::VecDequeIntoIter)] S = std::collections::vec_deque::IntoIter<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> VecDequeIntoIter<T, S> {
        /// Wrap a cursor backend without copying or converting its items.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }

    #[rils_impl]
    impl<T, S: std::iter::Iterator> std::iter::Iterator for VecDequeIntoIter<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;

        /// Returns the next owned element from the front.
        fn next(&mut self) -> std::option::Option<Self::Item> {
            self.0.next()
        }
    }

    impl<T> From<std::collections::vec_deque::IntoIter<T>> for VecDequeIntoIter<T> {
        fn from(cursor: std::collections::vec_deque::IntoIter<T>) -> Self {
            Self::with_storage(cursor)
        }
    }

    /// An owning iterator over heap elements in storage order.
    #[rils_struct]
    pub struct BinaryHeapIntoIter<
        T,
        #[rils_storage(cursor(T), rils_stdlib::stdlib::collections::BinaryHeapIntoIter)] S = std::collections::binary_heap::IntoIter<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> BinaryHeapIntoIter<T, S> {
        /// Wrap a cursor backend without copying or converting its items.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }

    #[rils_impl]
    impl<T, S: std::iter::Iterator> std::iter::Iterator for BinaryHeapIntoIter<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;

        /// Returns the next owned element in storage order.
        fn next(&mut self) -> std::option::Option<Self::Item> {
            self.0.next()
        }
    }

    impl<T> From<std::collections::binary_heap::IntoIter<T>> for BinaryHeapIntoIter<T> {
        fn from(cursor: std::collections::binary_heap::IntoIter<T>) -> Self {
            Self::with_storage(cursor)
        }
    }
}

pub use btree_map::{BTreeMap, BTreeMapIntoIter, btree_map_layout};
pub use btree_set::{BTreeSet, BTreeSetIntoIter, btree_set_layout};
pub use hash::{HashMap, HashMapIntoIter, HashSet, HashSetIntoIter};
pub use native::{BinaryHeapIntoIter, VecDequeIntoIter};
