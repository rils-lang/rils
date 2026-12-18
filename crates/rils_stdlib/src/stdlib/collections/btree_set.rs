//! BTreeSet methods over a replaceable storage backend.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::collections)]
mod native {
    /// An ordered set backed by a B-tree.
    #[rils_struct]
    pub struct BTreeSet<
        T,
        #[rils_storage(sequence, rils_stdlib::stdlib::collections::BTreeSet, backend = rils_stdlib::storage::Contiguous)] S = std::collections::BTreeSet<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> BTreeSet<T, S> {
        /// Wraps storage without copying its entries.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
        /// Returns the owned storage to its native caller.
        pub fn into_storage(self) -> S {
            self.0
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceNew> BTreeSet<T, S> {
        /// Creates an empty collection.
        #[export_rils]
        pub fn new() -> Self {
            Self::with_storage(S::new())
        }
    }
    #[rils_impl]
    impl<T, S: rils_stdlib::storage::SequenceNew> Default for BTreeSet<T, S> {
        /// Creates an empty collection without constructing any elements.
        fn default() -> Self {
            Self::new()
        }
    }
    #[rils_impl]
    impl<T: Clone, S: Clone> Clone for BTreeSet<T, S> {
        /// Clones every element into a new BTreeSet.
        #[rils_context(rils_stdlib::stdlib::clone::context::clone)]
        fn clone(&self) -> Self {
            Self::with_storage(self.0.clone())
        }
    }
    #[rils_impl]
    impl<T: PartialEq, S: PartialEq> PartialEq for BTreeSet<T, S> {
        /// Compares elements in sorted order.
        #[rils_sequence_context(rils_stdlib::stdlib::comparison::context::sequence_eq)]
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
    #[rils_impl]
    impl<T: Eq, S: Eq> Eq for BTreeSet<T, S> {}
    impl<T, S: rils_stdlib::storage::SequenceRead> BTreeSet<T, S> {
        /// Returns the number of entries.
        #[export_rils]
        pub fn len(&self) -> usize {
            self.0.len()
        }
        /// Returns whether the collection is empty.
        #[export_rils]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceClear> BTreeSet<T, S> {
        /// Removes all entries.
        #[export_rils]
        #[rils_return(())]
        pub fn clear(&mut self) -> S::ClearOutput {
            self.0.clear()
        }
    }
    impl<T, S> BTreeSet<T, S> {
        /// Retains only the elements specified by the predicate.
        #[export_rils]
        #[rils_where(F: core::ops::FnMut<(&T,), bool>)]
        #[rils_sequence_context(rils_stdlib::storage::retain::set_retain)]
        #[rils_return(())]
        pub fn retain<F>(&mut self, predicate: F) -> S::RetainOutput
        where
            S: rils_stdlib::storage::SequenceRetain<F>,
        {
            self.0.retain(predicate)
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceIter> BTreeSet<T, S> {
        /// Borrows each entry without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<&T>)]
        pub fn iter(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
    }
    #[rils_impl]
    impl<T, S: rils_stdlib::storage::SequenceIntoIter> IntoIterator for BTreeSet<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;
        #[rils_associated(BTreeSetIntoIter<T>)]
        type IntoIter = S::IntoIter;
        /// Consumes the collection and yields owned entries.
        fn into_iter(self) -> Self::IntoIter {
            self.0.into_iter()
        }
    }
    impl<T, S: rils_stdlib::storage::SetInsert<T>> BTreeSet<T, S> {
        /// Inserts a value and reports whether it was new.
        #[export_rils]
        #[rils_where(T: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_insert)]
        #[rils_return(bool)]
        pub fn insert(&mut self, value: T) -> S::InsertOutput {
            self.0
                .insert(value, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<T, S: rils_stdlib::storage::SetRemove<T>> BTreeSet<T, S> {
        /// Removes a value and reports whether it was present.
        #[export_rils]
        #[rils_key_ref]
        #[rils_where(T: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_remove)]
        #[rils_return(bool)]
        pub fn remove(&mut self, value: &T) -> S::RemoveOutput {
            self.0
                .remove(value, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<T, S: rils_stdlib::storage::SetSearch<T>> BTreeSet<T, S> {
        /// Returns whether a value is present.
        #[export_rils]
        #[rils_key_ref]
        #[rils_where(T: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_contains)]
        #[rils_return(bool)]
        pub fn contains(&self, value: &T) -> S::SearchOutput {
            self.0
                .contains(value, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<T, S: rils_stdlib::storage::SetGet<T>> BTreeSet<T, S> {
        /// Returns a lexical shared reference to the stored element equal to `value`.
        #[export_rils]
        #[rils_key_ref]
        #[rils_receiver_only_borrow]
        #[rils_where(T: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_get)]
        #[rils_return(Option<&T>)]
        pub fn get(&self, value: &T) -> S::GetOutput<'_> {
            self.0.get(value, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<T, S: rils_stdlib::storage::SetRelations> BTreeSet<T, S> {
        /// Returns whether every element is present in the other set.
        #[export_rils]
        #[rils_where(T: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_subset)]
        #[rils_return(bool)]
        pub fn is_subset(&self, other: &Self) -> S::RelationOutput {
            self.0
                .is_subset(&other.0, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<T, S: rils_stdlib::storage::SetRelations> BTreeSet<T, S> {
        /// Returns whether this set contains every element of the other set.
        #[export_rils]
        #[rils_where(T: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_superset)]
        #[rils_return(bool)]
        pub fn is_superset(&self, other: &Self) -> S::RelationOutput {
            self.0
                .is_superset(&other.0, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<T, S: rils_stdlib::storage::SetRelations> BTreeSet<T, S> {
        /// Returns whether the sets share no elements.
        #[export_rils]
        #[rils_where(T: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_disjoint)]
        #[rils_return(bool)]
        pub fn is_disjoint(&self, other: &Self) -> S::RelationOutput {
            self.0
                .is_disjoint(&other.0, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<T, S: rils_stdlib::storage::SetAlgebra> BTreeSet<T, S> {
        /// Clones the union into a new set.
        #[export_rils]
        #[rils_where(T: Ord + Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_union)]
        #[rils_return(Self)]
        pub fn union(&self, other: &Self) -> S::AlgebraOutput<BTreeSet<T, S::Storage>> {
            self.0.union(
                &other.0,
                rils_stdlib::storage::KeyPolicy::Ordered,
                BTreeSet::with_storage,
            )
        }
    }
    impl<T, S: rils_stdlib::storage::SetAlgebra> BTreeSet<T, S> {
        /// Clones the intersection into a new set.
        #[export_rils]
        #[rils_where(T: Ord + Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_intersection)]
        #[rils_return(Self)]
        pub fn intersection(&self, other: &Self) -> S::AlgebraOutput<BTreeSet<T, S::Storage>> {
            self.0.intersection(
                &other.0,
                rils_stdlib::storage::KeyPolicy::Ordered,
                BTreeSet::with_storage,
            )
        }
    }
    impl<T, S: rils_stdlib::storage::SetAlgebra> BTreeSet<T, S> {
        /// Clones elements absent from the other set.
        #[export_rils]
        #[rils_where(T: Ord + Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_difference)]
        #[rils_return(Self)]
        pub fn difference(&self, other: &Self) -> S::AlgebraOutput<BTreeSet<T, S::Storage>> {
            self.0.difference(
                &other.0,
                rils_stdlib::storage::KeyPolicy::Ordered,
                BTreeSet::with_storage,
            )
        }
    }
    impl<T, S: rils_stdlib::storage::SetAlgebra> BTreeSet<T, S> {
        /// Clones elements present in exactly one set.
        #[export_rils]
        #[rils_where(T: Ord + Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_symmetric_difference)]
        #[rils_return(Self)]
        pub fn symmetric_difference(
            &self,
            other: &Self,
        ) -> S::AlgebraOutput<BTreeSet<T, S::Storage>> {
            self.0.symmetric_difference(
                &other.0,
                rils_stdlib::storage::KeyPolicy::Ordered,
                BTreeSet::with_storage,
            )
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceClone> BTreeSet<T, S> {
        /// Clones the smallest element.
        #[export_rils]
        #[rils_where(T: Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_first_cloned)]
        #[rils_return(Option<T>)]
        pub fn first_cloned(&self) -> S::CloneOutput {
            self.0.front_cloned()
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceClone> BTreeSet<T, S> {
        /// Clones the largest element.
        #[export_rils]
        #[rils_where(T: Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_last_cloned)]
        #[rils_return(Option<T>)]
        pub fn last_cloned(&self) -> S::CloneOutput {
            self.0.back_cloned()
        }
    }
    impl<T, S: rils_stdlib::storage::SequencePopBoundary> BTreeSet<T, S> {
        /// Removes and returns the smallest element.
        #[export_rils]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_pop_first)]
        #[rils_return(Option<T>)]
        pub fn pop_first(&mut self) -> S::PopBoundaryOutput {
            self.0.pop_first()
        }
        /// Removes and returns the largest element.
        #[export_rils]
        #[rils_sequence_context(rils_stdlib::storage::ordered::set_pop_last)]
        #[rils_return(Option<T>)]
        pub fn pop_last(&mut self) -> S::PopBoundaryOutput {
            self.0.pop_last()
        }
    }
    impl<T> std::ops::Deref for BTreeSet<T> {
        type Target = std::collections::BTreeSet<T>;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
    impl<T> std::ops::DerefMut for BTreeSet<T> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.0
        }
    }

    /// An owning iterator over the collection's entries.
    #[rils_struct]
    pub struct BTreeSetIntoIter<
        T,
        #[rils_storage(cursor(T), rils_stdlib::stdlib::collections::BTreeSetIntoIter)] S = std::collections::btree_set::IntoIter<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> BTreeSetIntoIter<T, S> {
        /// Wrap a cursor backend without copying or converting its items.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }
    #[rils_impl]
    impl<T, S: std::iter::Iterator> std::iter::Iterator for BTreeSetIntoIter<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;
        /// Returns the next owned entry.
        fn next(&mut self) -> std::option::Option<Self::Item> {
            self.0.next()
        }
    }
    impl<T> From<std::collections::btree_set::IntoIter<T>> for BTreeSetIntoIter<T> {
        fn from(cursor: std::collections::btree_set::IntoIter<T>) -> Self {
            Self::with_storage(cursor)
        }
    }

    #[rils_source_impl]
    impl<T> core::iter::IntoIterator for &core::collections::BTreeSet<T> {
        type Item = &T;
        type IntoIter = core::iter::Iter<&T>;
        /// Borrows each element of the ordered set as an iterator.
        fn into_iter(self) -> core::iter::Iter<&T> {
            self.iter()
        }
    }
}
pub use native::{BTreeSet, BTreeSetIntoIter};

pub const NATIVE_FORMAT_BTREESET: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| btree_set_layout::matches(layout.rils_type()) && layout.is_sequence(),
        super::format::format_set_view,
    )
    .with_capability(|ty, kind| {
        use rils_syntax::{Type, format::FormatKind};
        match ty {
            Type::Named { name, arguments }
                if name == "BTreeSet" && arguments.len() == 1 && kind == FormatKind::Debug =>
            {
                Some(arguments.clone())
            }
            _ => None,
        }
    });

pub const NATIVE_EQUALITY_BTREESET: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::view(
        |layout| btree_set_layout::matches(layout.rils_type()) && layout.is_sequence(),
        super::equality::sequence_equal,
    );
