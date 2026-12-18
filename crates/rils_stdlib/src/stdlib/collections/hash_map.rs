//! HashMap methods over a replaceable storage backend.
use rils_stdlib_macros::decl_rils;

#[decl_rils(core::collections)]
mod native {
    use ::core::hash::Hash;

    /// An owned hash map.
    #[rils_struct]
    pub struct HashMap<
        K,
        V,
        #[rils_storage(sequence((K, V)), rils_stdlib::stdlib::collections::HashMap, backend = rils_stdlib::storage::Contiguous)] S = std::collections::HashMap<K, V>,
    >(S, std::marker::PhantomData<(K, V)>);

    impl<K, V, S> HashMap<K, V, S> {
        /// Wraps storage without copying its entries.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
        /// Returns the owned storage to its native caller.
        pub fn into_storage(self) -> S {
            self.0
        }
    }
    impl<K, V, S: rils_stdlib::storage::SequenceNew> HashMap<K, V, S> {
        /// Creates an empty collection.
        #[export_rils]
        pub fn new() -> Self {
            Self::with_storage(S::new())
        }
    }
    #[rils_impl]
    impl<K, V, S: rils_stdlib::storage::SequenceNew> Default for HashMap<K, V, S> {
        /// Creates an empty collection without constructing any entries.
        fn default() -> Self {
            Self::new()
        }
    }
    #[rils_impl]
    impl<K: Clone, V: Clone, S: Clone> Clone for HashMap<K, V, S> {
        /// Clones every key-value pair into a new HashMap.
        #[rils_context(rils_stdlib::stdlib::clone::context::clone)]
        fn clone(&self) -> Self {
            Self::with_storage(self.0.clone())
        }
    }
    #[rils_impl]
    impl<K: Eq + Hash, V: PartialEq, S: PartialEq> PartialEq for HashMap<K, V, S> {
        /// Compares entries independent of iteration order.
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_eq)]
        #[rils_callback_fixed(core::hash::Hash, hash, core::hash::DefaultHasher)]
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }
    #[rils_impl]
    impl<K: Eq + Hash, V: Eq, S: Eq> Eq for HashMap<K, V, S> {}
    impl<K, V, S: rils_stdlib::storage::SequenceRead> HashMap<K, V, S> {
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
    impl<K, V, S: rils_stdlib::storage::SequenceClear> HashMap<K, V, S> {
        /// Removes all entries.
        #[export_rils]
        #[rils_return(())]
        pub fn clear(&mut self) -> S::ClearOutput {
            self.0.clear()
        }
    }
    impl<K, V, S> HashMap<K, V, S> {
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
    impl<K, V, S: rils_stdlib::storage::SequenceIter> HashMap<K, V, S> {
        /// Borrows each entry without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<(&K, &V)>)]
        pub fn iter(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
        /// Borrows each key without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<&K>)]
        pub fn keys(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
        /// Borrows each value without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<&V>)]
        pub fn values(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
    }
    impl<K, V, S: rils_stdlib::storage::SequenceIterMut> HashMap<K, V, S> {
        /// Borrows each key immutably and each value mutably without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<(&K, &mut V)>)]
        pub fn iter_mut(&mut self) -> S::IterMutOutput<'_> {
            self.0.iter_mut()
        }
        /// Borrows each value mutably without consuming the collection.
        #[export_rils]
        #[rils_return(Iter<&mut V>)]
        pub fn values_mut(&mut self) -> S::IterMutOutput<'_> {
            self.0.iter_mut()
        }
    }
    #[rils_impl]
    impl<K, V, S: rils_stdlib::storage::SequenceIntoIter> IntoIterator for HashMap<K, V, S> {
        #[rils_associated((K, V))]
        type Item = S::Item;
        #[rils_associated(HashMapIntoIter<K, V>)]
        type IntoIter = S::IntoIter;
        /// Consumes the collection and yields owned entries.
        fn into_iter(self) -> Self::IntoIter {
            self.0.into_iter()
        }
    }
    #[rils_where(K: Eq + Hash)]
    impl<K, V, S: rils_stdlib::storage::MapInsert<K, V>> HashMap<K, V, S> {
        /// Inserts an entry and returns the previous value.
        #[export_rils]
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_insert)]
        #[rils_callback_fixed(core::hash::Hash, hash, core::hash::DefaultHasher)]
        #[rils_return(Option<V>)]
        pub fn insert(&mut self, key: K, value: V) -> S::InsertOutput {
            self.0
                .insert(key, value, rils_stdlib::storage::KeyPolicy::Hash)
        }
    }
    #[rils_where(K: Eq + Hash)]
    impl<K, V, S: rils_stdlib::storage::MapRemove<K>> HashMap<K, V, S> {
        /// Removes a key and returns its value.
        #[export_rils]
        #[rils_key_ref]
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_remove)]
        #[rils_callback_fixed(core::hash::Hash, hash, core::hash::DefaultHasher)]
        #[rils_return(Option<V>)]
        pub fn remove(&mut self, key: &K) -> S::RemoveOutput {
            self.0.remove(key, rils_stdlib::storage::KeyPolicy::Hash)
        }
    }
    #[rils_where(K: Eq + Hash)]
    impl<K, V, S: rils_stdlib::storage::MapSearch<K>> HashMap<K, V, S> {
        /// Returns whether a key is present.
        #[export_rils]
        #[rils_key_ref]
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_contains)]
        #[rils_callback_fixed(core::hash::Hash, hash, core::hash::DefaultHasher)]
        #[rils_return(bool)]
        pub fn contains_key(&self, key: &K) -> S::SearchOutput {
            self.0
                .contains_key(key, rils_stdlib::storage::KeyPolicy::Hash)
        }
    }
    #[rils_where(K: Eq + Hash)]
    impl<K, V, S: rils_stdlib::storage::MapGet<K>> HashMap<K, V, S> {
        /// Returns a lexical shared reference to the value corresponding to the key.
        #[export_rils]
        #[rils_key_ref]
        #[rils_receiver_only_borrow]
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_get)]
        #[rils_callback_fixed(core::hash::Hash, hash, core::hash::DefaultHasher)]
        #[rils_return(Option<&V>)]
        pub fn get(&self, key: &K) -> S::GetOutput<'_> {
            self.0.get(key, rils_stdlib::storage::KeyPolicy::Hash)
        }
        /// Returns lexical shared references to the stored key-value pair.
        #[export_rils]
        #[rils_key_ref]
        #[rils_receiver_only_borrow]
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_get_key_value)]
        #[rils_callback_fixed(core::hash::Hash, hash, core::hash::DefaultHasher)]
        #[rils_return(Option<(&K, &V)>)]
        pub fn get_key_value(&self, key: &K) -> S::GetKeyValueOutput<'_> {
            self.0
                .get_key_value(key, rils_stdlib::storage::KeyPolicy::Hash)
        }
    }
    #[rils_where(K: Eq + Hash)]
    impl<K, V, S: rils_stdlib::storage::MapGetMut<K>> HashMap<K, V, S> {
        /// Returns a lexical mutable reference to the value corresponding to the key.
        #[export_rils]
        #[rils_key_ref]
        #[rils_receiver_only_borrow]
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_get_mut)]
        #[rils_callback_fixed(core::hash::Hash, hash, core::hash::DefaultHasher)]
        #[rils_return(Option<&mut V>)]
        pub fn get_mut(&mut self, key: &K) -> S::GetMutOutput<'_> {
            self.0.get_mut(key, rils_stdlib::storage::KeyPolicy::Hash)
        }
    }
    #[rils_where(K: Eq + Hash, V: Clone)]
    impl<K, V, S: rils_stdlib::storage::MapClone<K>> HashMap<K, V, S> {
        /// Explicitly clones the value for a key.
        #[export_rils]
        #[rils_key_ref]
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_get_cloned)]
        #[rils_callback_fixed(core::hash::Hash, hash, core::hash::DefaultHasher)]
        #[rils_return(Option<V>)]
        pub fn get_cloned(&self, key: &K) -> S::CloneOutput {
            self.0
                .get_cloned(key, rils_stdlib::storage::KeyPolicy::Hash)
        }
    }
    #[rils_where(K: Clone)]
    impl<K, V, S: rils_stdlib::storage::MapKeys> HashMap<K, V, S> {
        /// Clones all keys into an owned iterator.
        #[export_rils]
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_keys_cloned)]
        #[rils_callback_receiver(core::clone::Clone, clone, 0)]
        #[rils_return(Iter<K>)]
        pub fn keys_cloned(&self) -> S::KeysOutput {
            self.0.keys_cloned()
        }
    }
    #[rils_where(V: Clone)]
    impl<K, V, S: rils_stdlib::storage::MapValues> HashMap<K, V, S> {
        /// Clones all values into an owned iterator.
        #[export_rils]
        #[rils_sequence_context(rils_stdlib::storage::hashed::map_values_cloned)]
        #[rils_callback_receiver(core::clone::Clone, clone, 0)]
        #[rils_return(Iter<V>)]
        pub fn values_cloned(&self) -> S::ValuesOutput {
            self.0.values_cloned()
        }
    }
    impl<K, V> std::ops::Deref for HashMap<K, V> {
        type Target = std::collections::HashMap<K, V>;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
    impl<K, V> std::ops::DerefMut for HashMap<K, V> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.0
        }
    }

    /// An owning iterator over the collection's entries.
    #[rils_struct]
    pub struct HashMapIntoIter<
        K,
        V,
        #[rils_storage(cursor((K, V)), rils_stdlib::stdlib::collections::HashMapIntoIter)] S = std::collections::hash_map::IntoIter<K, V>,
    >(S, std::marker::PhantomData<(K, V)>);

    impl<K, V, S> HashMapIntoIter<K, V, S> {
        /// Wrap a cursor backend without copying or converting its items.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }
    #[rils_impl]
    impl<K, V, S: std::iter::Iterator> std::iter::Iterator for HashMapIntoIter<K, V, S> {
        #[rils_associated((K, V))]
        type Item = S::Item;
        /// Returns the next owned entry.
        fn next(&mut self) -> std::option::Option<Self::Item> {
            self.0.next()
        }
    }
    impl<K, V> From<std::collections::hash_map::IntoIter<K, V>> for HashMapIntoIter<K, V> {
        fn from(cursor: std::collections::hash_map::IntoIter<K, V>) -> Self {
            Self::with_storage(cursor)
        }
    }

    #[rils_source_impl]
    impl<K, V> core::iter::IntoIterator for &core::collections::HashMap<K, V> {
        type Item = (&K, &V);
        type IntoIter = core::iter::Iter<(&K, &V)>;
        /// Borrows each entry of the map as an iterator.
        fn into_iter(self) -> core::iter::Iter<(&K, &V)> {
            self.iter()
        }
    }

    #[rils_source_impl]
    impl<K, V> core::iter::IntoIterator for &mut core::collections::HashMap<K, V> {
        type Item = (&K, &mut V);
        type IntoIter = core::iter::Iter<(&K, &mut V)>;
        /// Mutably borrows each value of the map with shared key references.
        fn into_iter(self) -> core::iter::Iter<(&K, &mut V)> {
            self.iter_mut()
        }
    }
}
pub use native::{HashMap, HashMapIntoIter};

pub const NATIVE_FORMAT_HASHMAP: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| hash_map_layout::matches(layout.rils_type()) && layout.is_sequence(),
        super::format::format_map_view,
    )
    .with_capability(|ty, kind| {
        use rils_syntax::{Type, format::FormatKind};
        match ty {
            Type::Named { name, arguments }
                if name == "HashMap" && arguments.len() == 2 && kind == FormatKind::Debug =>
            {
                Some(arguments.clone())
            }
            _ => None,
        }
    });
