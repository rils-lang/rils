//! BTreeMap methods over a replaceable storage backend.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::collections)]
mod native {
    /// An ordered map backed by a B-tree.
    #[rils_struct]
    pub struct BTreeMap<
        K,
        V,
        #[rils_storage(sequence((K, V)), rils_stdlib::stdlib::collections::BTreeMap, backend = rils_stdlib::storage::Contiguous)] S = std::collections::BTreeMap<K, V>,
    >(S, std::marker::PhantomData<(K, V)>);

    impl<K, V, S> BTreeMap<K, V, S> {
        /// Wraps storage without copying its entries.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
        /// Returns the owned storage to its native caller.
        pub fn into_storage(self) -> S {
            self.0
        }
    }
    impl<K, V, S: rils_stdlib::storage::SequenceNew> BTreeMap<K, V, S> {
        /// Creates an empty collection.
        #[export_rils]
        pub fn new() -> Self {
            Self::with_storage(S::new())
        }
    }
    #[rils_impl]
    impl<K, V, S: rils_stdlib::storage::SequenceNew> Default for BTreeMap<K, V, S> {
        /// Creates an empty collection without constructing any entries.
        fn default() -> Self {
            Self::new()
        }
    }
    #[rils_impl]
    impl<K: Clone, V: Clone, S: Clone> Clone for BTreeMap<K, V, S> {
        /// Clones every key-value pair into a new BTreeMap.
        #[rils_context(rils_stdlib::stdlib::clone::context::clone)]
        fn clone(&self) -> Self {
            Self::with_storage(self.0.clone())
        }
    }
    #[rils_impl]
    impl<K: PartialEq, V: PartialEq, S: PartialEq> PartialEq for BTreeMap<K, V, S> {
        /// Compares entries in sorted key order.
        #[rils_sequence_context(rils_stdlib::stdlib::comparison::context::sequence_eq)]
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
    #[rils_impl]
    impl<K: Eq, V: Eq, S: Eq> Eq for BTreeMap<K, V, S> {}
    impl<K, V, S: rils_stdlib::storage::SequenceRead> BTreeMap<K, V, S> {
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
    impl<K, V, S: rils_stdlib::storage::SequenceClear> BTreeMap<K, V, S> {
        /// Removes all entries.
        #[export_rils]
        #[rils_return(())]
        pub fn clear(&mut self) -> S::ClearOutput {
            self.0.clear()
        }
    }
    impl<K, V, S> BTreeMap<K, V, S> {
        /// Retains only the entries specified by the predicate.
        #[export_rils]
        #[rils_where(F: core::ops::FnMut<(&K, &mut V), bool>)]
        #[rils_sequence_context(rils_stdlib::storage::retain::map_retain)]
        #[rils_return(())]
        pub fn retain<F>(&mut self, predicate: F) -> S::RetainOutput
        where
            S: rils_stdlib::storage::MapRetain<F>,
        {
            self.0.retain(predicate)
        }
    }
    impl<K, V, S: rils_stdlib::storage::SequenceIter> BTreeMap<K, V, S> {
        /// Borrows each entry without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<(&K, &V)>)]
        pub fn iter(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
        /// Borrows each key in sorted order without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<&K>)]
        pub fn keys(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
        /// Borrows each value in sorted key order without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<&V>)]
        pub fn values(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
    }
    impl<K, V, S: rils_stdlib::storage::SequenceIterMut> BTreeMap<K, V, S> {
        /// Borrows each key immutably and each value mutably without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<(&K, &mut V)>)]
        pub fn iter_mut(&mut self) -> S::IterMutOutput<'_> {
            self.0.iter_mut()
        }
        /// Borrows each value mutably in sorted key order without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<&mut V>)]
        pub fn values_mut(&mut self) -> S::IterMutOutput<'_> {
            self.0.iter_mut()
        }
    }
    #[rils_impl]
    impl<K, V, S: rils_stdlib::storage::SequenceIntoIter> IntoIterator for BTreeMap<K, V, S> {
        #[rils_associated((K, V))]
        type Item = S::Item;
        #[rils_associated(BTreeMapIntoIter<K, V>)]
        type IntoIter = S::IntoIter;
        /// Consumes the collection and yields owned entries.
        fn into_iter(self) -> Self::IntoIter {
            self.0.into_iter()
        }
    }
    impl<K, V, S: rils_stdlib::storage::MapInsert<K, V>> BTreeMap<K, V, S> {
        /// Inserts an entry and returns the previous value.
        #[export_rils]
        #[rils_where(K: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_insert)]
        #[rils_return(Option<V>)]
        pub fn insert(&mut self, key: K, value: V) -> S::InsertOutput {
            self.0
                .insert(key, value, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<K, V, S: rils_stdlib::storage::MapRemove<K>> BTreeMap<K, V, S> {
        /// Removes a key and returns its value.
        #[export_rils]
        #[rils_key_ref]
        #[rils_where(K: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_remove)]
        #[rils_return(Option<V>)]
        pub fn remove(&mut self, key: &K) -> S::RemoveOutput {
            self.0.remove(key, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<K, V, S: rils_stdlib::storage::MapSearch<K>> BTreeMap<K, V, S> {
        /// Returns whether a key is present.
        #[export_rils]
        #[rils_key_ref]
        #[rils_where(K: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_contains)]
        #[rils_return(bool)]
        pub fn contains_key(&self, key: &K) -> S::SearchOutput {
            self.0
                .contains_key(key, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<K, V, S: rils_stdlib::storage::MapGet<K>> BTreeMap<K, V, S> {
        /// Returns a lexical shared reference to the value corresponding to the key.
        #[export_rils]
        #[rils_key_ref]
        #[rils_receiver_only_borrow]
        #[rils_where(K: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_get)]
        #[rils_return(Option<&V>)]
        pub fn get(&self, key: &K) -> S::GetOutput<'_> {
            self.0.get(key, rils_stdlib::storage::KeyPolicy::Ordered)
        }
        /// Returns lexical shared references to the stored key-value pair.
        #[export_rils]
        #[rils_key_ref]
        #[rils_receiver_only_borrow]
        #[rils_where(K: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_get_key_value)]
        #[rils_return(Option<(&K, &V)>)]
        pub fn get_key_value(&self, key: &K) -> S::GetKeyValueOutput<'_> {
            self.0
                .get_key_value(key, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<K, V, S: rils_stdlib::storage::MapGetMut<K>> BTreeMap<K, V, S> {
        /// Returns a lexical mutable reference to the value corresponding to the key.
        #[export_rils]
        #[rils_key_ref]
        #[rils_receiver_only_borrow]
        #[rils_where(K: Ord)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_get_mut)]
        #[rils_return(Option<&mut V>)]
        pub fn get_mut(&mut self, key: &K) -> S::GetMutOutput<'_> {
            self.0
                .get_mut(key, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<K, V, S: rils_stdlib::storage::MapClone<K>> BTreeMap<K, V, S> {
        /// Explicitly clones the value for a key.
        #[export_rils]
        #[rils_key_ref]
        #[rils_where(K: Ord, V: Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_get_cloned)]
        #[rils_return(Option<V>)]
        pub fn get_cloned(&self, key: &K) -> S::CloneOutput {
            self.0
                .get_cloned(key, rils_stdlib::storage::KeyPolicy::Ordered)
        }
    }
    impl<K, V, S: rils_stdlib::storage::MapBoundary> BTreeMap<K, V, S> {
        /// Clones the smallest key.
        #[export_rils]
        #[rils_where(K: Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_first_key_cloned)]
        #[rils_return(Option<K>)]
        pub fn first_key_cloned(&self) -> S::BoundaryOutput {
            self.0.first_key_cloned()
        }
    }
    impl<K, V, S: rils_stdlib::storage::MapBoundary> BTreeMap<K, V, S> {
        /// Clones the largest key.
        #[export_rils]
        #[rils_where(K: Clone)]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_last_key_cloned)]
        #[rils_return(Option<K>)]
        pub fn last_key_cloned(&self) -> S::BoundaryOutput {
            self.0.last_key_cloned()
        }
    }
    impl<K, V, S: rils_stdlib::storage::SequencePopBoundary> BTreeMap<K, V, S> {
        /// Removes and returns the smallest key-value pair.
        #[export_rils]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_pop_first)]
        #[rils_return(Option<(K, V)>)]
        pub fn pop_first(&mut self) -> S::PopBoundaryOutput {
            self.0.pop_first()
        }
        /// Removes and returns the largest key-value pair.
        #[export_rils]
        #[rils_sequence_context(rils_stdlib::storage::ordered::map_pop_last)]
        #[rils_return(Option<(K, V)>)]
        pub fn pop_last(&mut self) -> S::PopBoundaryOutput {
            self.0.pop_last()
        }
    }
    impl<K, V> std::ops::Deref for BTreeMap<K, V> {
        type Target = std::collections::BTreeMap<K, V>;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
    impl<K, V> std::ops::DerefMut for BTreeMap<K, V> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.0
        }
    }

    /// An owning iterator over the collection's entries.
    #[rils_struct]
    pub struct BTreeMapIntoIter<
        K,
        V,
        #[rils_storage(cursor((K, V)), rils_stdlib::stdlib::collections::BTreeMapIntoIter)] S = std::collections::btree_map::IntoIter<K, V>,
    >(S, std::marker::PhantomData<(K, V)>);

    impl<K, V, S> BTreeMapIntoIter<K, V, S> {
        /// Wrap a cursor backend without copying or converting its items.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }
    #[rils_impl]
    impl<K, V, S: std::iter::Iterator> std::iter::Iterator for BTreeMapIntoIter<K, V, S> {
        #[rils_associated((K, V))]
        type Item = S::Item;
        /// Returns the next owned entry.
        fn next(&mut self) -> std::option::Option<Self::Item> {
            self.0.next()
        }
    }
    impl<K, V> From<std::collections::btree_map::IntoIter<K, V>> for BTreeMapIntoIter<K, V> {
        fn from(cursor: std::collections::btree_map::IntoIter<K, V>) -> Self {
            Self::with_storage(cursor)
        }
    }

    #[rils_source_impl]
    impl<K, V> core::iter::IntoIterator for &core::collections::BTreeMap<K, V> {
        type Item = (&K, &V);
        type IntoIter = core::iter::Iter<(&K, &V)>;
        /// Borrows each entry of the ordered map as an iterator.
        fn into_iter(self) -> core::iter::Iter<(&K, &V)> {
            self.iter()
        }
    }

    #[rils_source_impl]
    impl<K, V> core::iter::IntoIterator for &mut core::collections::BTreeMap<K, V> {
        type Item = (&K, &mut V);
        type IntoIter = core::iter::Iter<(&K, &mut V)>;
        /// Mutably borrows each value of the ordered map with shared key references.
        fn into_iter(self) -> core::iter::Iter<(&K, &mut V)> {
            self.iter_mut()
        }
    }
}
pub use native::{BTreeMap, BTreeMapIntoIter};

pub const NATIVE_FORMAT_BTREEMAP: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| btree_map_layout::matches(layout.rils_type()) && layout.is_sequence(),
        super::format::format_map_view,
    )
    .with_capability(|ty, kind| {
        use rils_syntax::{Type, format::FormatKind};
        match ty {
            Type::Named { name, arguments }
                if name == "BTreeMap" && arguments.len() == 2 && kind == FormatKind::Debug =>
            {
                Some(arguments.clone())
            }
            _ => None,
        }
    });

pub const NATIVE_EQUALITY_BTREEMAP: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::view(
        |layout| btree_map_layout::matches(layout.rils_type()) && layout.is_sequence(),
        super::equality::sequence_equal,
    );
