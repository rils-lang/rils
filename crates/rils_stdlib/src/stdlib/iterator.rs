//! Iterator adapters used by collection wrappers.

use rils_stdlib_macros::decl_rils;

mod output;
pub mod sum;

/// The standard sequence cursor type, with its complete yielded item type.
pub fn iter_type(item: crate::Type) -> crate::Type {
    crate::Type::Named {
        name: "Iter".into(),
        arguments: vec![item],
    }
}

#[decl_rils(core::iter)]
mod native {
    /// An iterator over owned or borrowed sequence elements.
    #[rils_struct]
    pub struct Iter<
        T,
        #[rils_storage(cursor(T), rils_stdlib::stdlib::iterator::Iter)] S = RustCursor<T>,
    >(S, std::marker::PhantomData<T>);

    /// The ordinary Rust storage used when no execution backend is supplied.
    pub enum RustCursor<T> {
        Owned(std::vec::IntoIter<T>),
        Generated(std::boxed::Box<dyn std::iter::Iterator<Item = T>>),
    }

    impl<T> std::iter::Iterator for RustCursor<T> {
        type Item = T;

        fn next(&mut self) -> std::option::Option<T> {
            match self {
                Self::Owned(items) => items.next(),
                Self::Generated(items) => items.next(),
            }
        }
    }

    impl<T, S> Iter<T, S> {
        /// Wrap a cursor backend without copying or converting its items.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }

    impl<T> From<std::vec::Vec<T>> for Iter<T> {
        fn from(values: std::vec::Vec<T>) -> Self {
            Self::with_storage(RustCursor::Owned(values.into_iter()))
        }
    }

    impl<T> Iter<T> {
        pub fn into_inner(self) -> std::option::Option<std::vec::IntoIter<T>> {
            match self.0 {
                RustCursor::Owned(values) => Some(values),
                _ => None,
            }
        }
    }

    impl<T: 'static> Iter<T> {
        pub fn from_generator(items: impl std::iter::Iterator<Item = T> + 'static) -> Self {
            Self::with_storage(RustCursor::Generated(std::boxed::Box::new(items)))
        }
    }

    #[rils_impl]
    impl<T, S: std::iter::Iterator> std::iter::Iterator for Iter<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;

        /// Advances the iterator and borrows its next item.
        fn next(&mut self) -> std::option::Option<Self::Item> {
            self.0.next()
        }
    }

    /// A stateful sequence producer.
    #[rils_trait]
    pub trait Iterator: ::std::iter::Iterator {
        /// The yielded item type.
        type Item;

        /// Advances the iterator.
        fn next(&mut self) -> Option<<Self as Iterator>::Item>;
        /// Consumes the iterator and returns the remaining item count.
        fn count(self) -> usize {
            let mut iterator = self;
            let mut count = 0usize;
            while core::iter::Iterator::next(&mut iterator).is_some() {
                count = count + 1usize;
            }
            count
        }
        /// Consumes the iterator and returns its final item.
        fn last(self) -> Option<<Self as Iterator>::Item> {
            let mut iterator = self;
            let mut last: Option<<Self as Iterator>::Item> = None;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                last = item;
            }
            last
        }
        /// Advances to and returns the nth remaining item.
        fn nth(&mut self, index: usize) -> Option<<Self as Iterator>::Item> {
            let mut remaining = index;
            while remaining > 0usize {
                if core::iter::Iterator::next(self).is_none() {
                    return None;
                }
                remaining = remaining - 1usize;
            }
            core::iter::Iterator::next(self)
        }
        /// Consumes the iterator and collects its items into a Vec.
        fn collect_vec(self) -> Vec<<Self as Iterator>::Item> {
            let mut iterator = self;
            let mut values = Vec::new();
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                values.push(item.unwrap());
            }
            values
        }
        /// Lazily yields at most the first n remaining items.
        #[rils_native_default]
        fn take(self, count: usize) -> Iter<<Self as Iterator>::Item>;
        /// Lazily discards the first n remaining items and yields the rest.
        #[rils_native_default]
        fn skip(self, count: usize) -> Iter<<Self as Iterator>::Item>;
        /// Reverses the remaining items of this double-ended built-in iterator.
        fn rev(self) -> Iter<<Self as Iterator>::Item> {
            let mut values = self.collect_vec();
            let mut reversed = Vec::new();
            loop {
                let item = values.pop();
                if item.is_none() {
                    break;
                }
                reversed.push(item.unwrap());
            }
            reversed.into_iter()
        }
        /// Lazily transforms each remaining item with the supplied function.
        #[rils_native_default]
        fn map<U, F: FnMut<(<Self as Iterator>::Item,), U>>(self, transform: F) -> Iter<U>;
        /// Lazily keeps items for which the predicate returns true.
        #[rils_native_default]
        fn filter<F: FnMut<(&<Self as Iterator>::Item,), bool>>(
            self,
            predicate: F,
        ) -> Iter<<Self as Iterator>::Item>;
        /// Lazily transforms and keeps items for which the function returns Some.
        #[rils_native_default]
        fn filter_map<U, F: FnMut<(<Self as Iterator>::Item,), Option<U>>>(
            self,
            transform: F,
        ) -> Iter<U>;
        /// Lazily zips two iterators into pairs until either iterator ends.
        #[rils_native_default]
        fn zip<U: core::iter::IntoIterator>(
            self,
            other: U,
        ) -> Iter<(
            <Self as Iterator>::Item,
            <U as core::iter::IntoIterator>::Item,
        )>;
        /// Lazily chains this iterator with another iterable of the same item type.
        #[rils_native_default]
        fn chain<U: core::iter::IntoIterator<Item = <Self as Iterator>::Item>>(
            self,
            other: U,
        ) -> Iter<<Self as Iterator>::Item>;
        /// Lazily maps each item to an iterable and flattens one level.
        #[rils_native_default]
        fn flat_map<U: core::iter::IntoIterator, F: FnMut<(<Self as Iterator>::Item,), U>>(
            self,
            transform: F,
        ) -> Iter<<U as core::iter::IntoIterator>::Item>;
        /// Lazily flattens one level of nested iterables.
        #[rils_native_default]
        fn flatten(self) -> Iter<<<Self as Iterator>::Item as core::iter::IntoIterator>::Item>;
        /// Lazily yields items while the predicate returns true, then stops.
        #[rils_native_default]
        fn take_while<F: FnMut<(&<Self as Iterator>::Item,), bool>>(
            self,
            predicate: F,
        ) -> Iter<<Self as Iterator>::Item>;
        /// Lazily skips items while the predicate returns true, then yields the rest.
        #[rils_native_default]
        fn skip_while<F: FnMut<(&<Self as Iterator>::Item,), bool>>(
            self,
            predicate: F,
        ) -> Iter<<Self as Iterator>::Item>;
        /// Lazily copies every immutable reference yielded by this iterator.
        #[rils_native_default]
        fn copied<T: Copy>(self) -> Iter<T>;
        /// Lazily clones every immutable reference yielded by this iterator.
        #[rils_native_default]
        fn cloned<T: Clone>(self) -> Iter<T>;
        /// Consumes the iterator and returns the minimum element.
        #[rils_native_default]
        fn min(self) -> Option<<Self as Iterator>::Item>;
        /// Consumes the iterator and returns the maximum element.
        #[rils_native_default]
        fn max(self) -> Option<<Self as Iterator>::Item>;
        /// Accumulates all remaining items from an initial value.
        fn fold<U, F: FnMut<(U, <Self as Iterator>::Item), U>>(
            self,
            initial: U,
            accumulate: F,
        ) -> U {
            let mut iterator = self;
            let mut result = initial;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                result = accumulate(result, item.unwrap());
            }
            result
        }
        /// Calls a function for every remaining item.
        fn for_each<F: FnMut<(<Self as Iterator>::Item,), ()>>(self, operation: F) {
            let mut iterator = self;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                operation(item.unwrap());
            }
        }
        /// Returns true when any item satisfies the predicate.
        fn any<F: FnMut<(<Self as Iterator>::Item,), bool>>(&mut self, predicate: F) -> bool {
            loop {
                let item = core::iter::Iterator::next(self);
                if item.is_none() {
                    return false;
                }
                if predicate(item.unwrap()) {
                    return true;
                }
            }
        }
        /// Returns true when every item satisfies the predicate.
        fn all<F: FnMut<(<Self as Iterator>::Item,), bool>>(&mut self, predicate: F) -> bool {
            loop {
                let item = core::iter::Iterator::next(self);
                if item.is_none() {
                    return true;
                }
                if !predicate(item.unwrap()) {
                    return false;
                }
            }
        }
        /// Returns the first item satisfying the predicate.
        fn find<F: FnMut<(&<Self as Iterator>::Item,), bool>>(
            &mut self,
            predicate: F,
        ) -> Option<<Self as Iterator>::Item> {
            loop {
                let item = core::iter::Iterator::next(self);
                if item.is_none() {
                    return None;
                }
                let value = item.unwrap();
                if predicate(&value) {
                    return Some(value);
                }
            }
        }
        /// Applies a function to each item and returns the first non-none result.
        fn find_map<B, F: FnMut<(<Self as Iterator>::Item,), Option<B>>>(
            &mut self,
            transform: F,
        ) -> Option<B> {
            loop {
                let item = core::iter::Iterator::next(self);
                if item.is_none() {
                    return None;
                }
                let mapped = transform(item.unwrap());
                if mapped.is_some() {
                    return mapped;
                }
            }
        }
        /// Returns the index of the first item satisfying the predicate.
        fn position<F: FnMut<(<Self as Iterator>::Item,), bool>>(
            &mut self,
            predicate: F,
        ) -> Option<usize> {
            let mut index = 0usize;
            loop {
                let item = core::iter::Iterator::next(self);
                if item.is_none() {
                    return None;
                }
                if predicate(item.unwrap()) {
                    return Some(index);
                }
                index = index + 1usize;
            }
        }
        /// Reduces the elements to a single one by repeatedly applying a reducing operation.
        fn reduce<
            F: FnMut<(<Self as Iterator>::Item, <Self as Iterator>::Item), <Self as Iterator>::Item>,
        >(
            self,
            accumulate: F,
        ) -> Option<<Self as Iterator>::Item> {
            let mut iterator = self;
            let first = core::iter::Iterator::next(&mut iterator);
            if first.is_none() {
                return None;
            }
            let mut result = first.unwrap();
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                result = accumulate(result, item.unwrap());
            }
            Some(result)
        }
        /// Consumes the iterator, creating two collections from it based on a predicate.
        fn partition<
            B: core::default::Default + core::iter::Extend<<Self as Iterator>::Item>,
            F: FnMut<(&<Self as Iterator>::Item,), bool>,
        >(
            self,
            predicate: F,
        ) -> (B, B) {
            let mut iterator = self;
            let mut left: B = <B as core::default::Default>::default();
            let mut right: B = <B as core::default::Default>::default();
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                if predicate(&value) {
                    <B as core::iter::Extend<<Self as Iterator>::Item>>::extend(&mut left, [value]);
                } else {
                    <B as core::iter::Extend<<Self as Iterator>::Item>>::extend(
                        &mut right,
                        [value],
                    );
                }
            }
            (left, right)
        }
        /// Sums the elements of an iterator.
        fn sum<S: core::iter::Sum<<Self as Iterator>::Item>>(self) -> S {
            <S as core::iter::Sum<<Self as Iterator>::Item>>::sum(self)
        }
        /// Lazily yields each remaining item together with its zero-based index.
        #[rils_native_default]
        fn enumerate(self) -> Iter<(usize, <Self as Iterator>::Item)>;
        /// Transforms an iterator into a collection.
        fn collect<B: core::iter::FromIterator<<Self as Iterator>::Item>>(self) -> B {
            <B as core::iter::FromIterator<<Self as Iterator>::Item>>::from_iter(self)
        }
    }

    /// Conversion into an iterator.
    #[rils_trait]
    pub trait IntoIterator: ::std::iter::IntoIterator {
        /// The item yielded by the resulting iterator.
        type Item;

        /// The concrete iterator produced by this conversion.
        type IntoIter;

        /// Consumes a value and creates an iterator.
        fn into_iter(self) -> <Self as IntoIterator>::IntoIter;
    }

    /// Every iterator consumes itself when converted into an iterator.
    #[rils_impl]
    impl<I: Iterator> IntoIterator for I {
        type Item = <I as Iterator>::Item;
        type IntoIter = I;

        fn into_iter(self) -> I {
            self
        }
    }

    /// Conversion from an iterator into a collection or aggregate type.
    #[rils_trait]
    pub trait FromIterator<A>: ::core::iter::FromIterator<A> {
        /// Creates a value from an iterator.
        fn from_iter<I: core::iter::IntoIterator<Item = A>>(iter: I) -> Self;
    }

    /// Extends a collection with the contents of an iterator.
    #[rils_trait]
    pub trait Extend<A>: ::core::iter::Extend<A> {
        /// Extends a collection with the contents of an iterator.
        fn extend<I: core::iter::IntoIterator<Item = A>>(&mut self, iter: I);
    }

    /// Collects items from an iterator into a `Vec`.
    #[rils_source_impl]
    impl<T> core::iter::FromIterator<T> for core::collections::Vec<T> {
        fn from_iter<I: core::iter::IntoIterator<Item = T>>(iter: I) -> core::collections::Vec<T> {
            let mut out = core::collections::Vec::new();
            for item in iter {
                out.push(item);
            }
            out
        }
    }

    /// Collects items from an iterator into a `VecDeque`.
    #[rils_source_impl]
    impl<T> core::iter::FromIterator<T> for core::collections::VecDeque<T> {
        fn from_iter<I: core::iter::IntoIterator<Item = T>>(
            iter: I,
        ) -> core::collections::VecDeque<T> {
            let mut out = core::collections::VecDeque::new();
            for item in iter {
                out.push_back(item);
            }
            out
        }
    }

    /// Collects key-value pairs from an iterator into a `HashMap`.
    #[rils_source_impl]
    impl<K: core::cmp::Eq + core::hash::Hash, V> core::iter::FromIterator<(K, V)>
        for core::collections::HashMap<K, V>
    {
        fn from_iter<I: core::iter::IntoIterator<Item = (K, V)>>(
            iter: I,
        ) -> core::collections::HashMap<K, V> {
            let mut out = core::collections::HashMap::new();
            for (key, value) in iter {
                out.insert(key, value);
            }
            out
        }
    }

    /// Collects key-value pairs from an iterator into a `BTreeMap`.
    #[rils_source_impl]
    impl<K: core::cmp::Ord, V> core::iter::FromIterator<(K, V)> for core::collections::BTreeMap<K, V> {
        fn from_iter<I: core::iter::IntoIterator<Item = (K, V)>>(
            iter: I,
        ) -> core::collections::BTreeMap<K, V> {
            let mut out = core::collections::BTreeMap::new();
            for (key, value) in iter {
                out.insert(key, value);
            }
            out
        }
    }

    /// Collects items from an iterator into a `HashSet`.
    #[rils_source_impl]
    impl<T: core::cmp::Eq + core::hash::Hash> core::iter::FromIterator<T>
        for core::collections::HashSet<T>
    {
        fn from_iter<I: core::iter::IntoIterator<Item = T>>(
            iter: I,
        ) -> core::collections::HashSet<T> {
            let mut out = core::collections::HashSet::new();
            for item in iter {
                out.insert(item);
            }
            out
        }
    }

    /// Collects items from an iterator into a `BTreeSet`.
    #[rils_source_impl]
    impl<T: core::cmp::Ord> core::iter::FromIterator<T> for core::collections::BTreeSet<T> {
        fn from_iter<I: core::iter::IntoIterator<Item = T>>(
            iter: I,
        ) -> core::collections::BTreeSet<T> {
            let mut out = core::collections::BTreeSet::new();
            for item in iter {
                out.insert(item);
            }
            out
        }
    }

    /// Collects ordered items from an iterator into a `BinaryHeap`.
    #[rils_source_impl]
    impl<T: core::cmp::Ord> core::iter::FromIterator<T> for core::collections::BinaryHeap<T> {
        fn from_iter<I: core::iter::IntoIterator<Item = T>>(
            iter: I,
        ) -> core::collections::BinaryHeap<T> {
            let mut out = core::collections::BinaryHeap::new();
            for item in iter {
                out.push(item);
            }
            out
        }
    }

    /// Collects characters from an iterator into an owned `string`.
    #[rils_source_impl]
    impl core::iter::FromIterator<char> for string {
        fn from_iter<I: core::iter::IntoIterator<Item = char>>(iter: I) -> string {
            let mut out = string::new();
            for ch in iter {
                out.push(ch);
            }
            out
        }
    }

    /// Collects string slices from an iterator into an owned `string`.
    #[rils_source_impl]
    impl core::iter::FromIterator<&str> for string {
        fn from_iter<I: core::iter::IntoIterator<Item = &str>>(iter: I) -> string {
            let mut out = string::new();
            for part in iter {
                out.push_str(part);
            }
            out
        }
    }

    /// Collects owned strings from an iterator into an owned `string`.
    #[rils_source_impl]
    impl core::iter::FromIterator<string> for string {
        fn from_iter<I: core::iter::IntoIterator<Item = string>>(iter: I) -> string {
            let mut out = string::new();
            for part in iter {
                out.push_str(part.as_str());
            }
            out
        }
    }

    /// Extends a `Vec` with elements from an iterator.
    #[rils_source_impl]
    impl<T> core::iter::Extend<T> for core::collections::Vec<T> {
        fn extend<I: core::iter::IntoIterator<Item = T>>(&mut self, iter: I) {
            for item in iter {
                self.push(item);
            }
        }
    }

    /// Extends a `VecDeque` with elements from an iterator.
    #[rils_source_impl]
    impl<T> core::iter::Extend<T> for core::collections::VecDeque<T> {
        fn extend<I: core::iter::IntoIterator<Item = T>>(&mut self, iter: I) {
            for item in iter {
                self.push_back(item);
            }
        }
    }

    /// Extends a `HashMap` with key-value pairs from an iterator.
    #[rils_source_impl]
    impl<K: core::cmp::Eq + core::hash::Hash, V> core::iter::Extend<(K, V)>
        for core::collections::HashMap<K, V>
    {
        fn extend<I: core::iter::IntoIterator<Item = (K, V)>>(&mut self, iter: I) {
            for (key, value) in iter {
                self.insert(key, value);
            }
        }
    }

    /// Extends a `BTreeMap` with key-value pairs from an iterator.
    #[rils_source_impl]
    impl<K: core::cmp::Ord, V> core::iter::Extend<(K, V)> for core::collections::BTreeMap<K, V> {
        fn extend<I: core::iter::IntoIterator<Item = (K, V)>>(&mut self, iter: I) {
            for (key, value) in iter {
                self.insert(key, value);
            }
        }
    }

    /// Extends a `HashSet` with elements from an iterator.
    #[rils_source_impl]
    impl<T: core::cmp::Eq + core::hash::Hash> core::iter::Extend<T> for core::collections::HashSet<T> {
        fn extend<I: core::iter::IntoIterator<Item = T>>(&mut self, iter: I) {
            for item in iter {
                self.insert(item);
            }
        }
    }

    /// Extends a `BTreeSet` with elements from an iterator.
    #[rils_source_impl]
    impl<T: core::cmp::Ord> core::iter::Extend<T> for core::collections::BTreeSet<T> {
        fn extend<I: core::iter::IntoIterator<Item = T>>(&mut self, iter: I) {
            for item in iter {
                self.insert(item);
            }
        }
    }

    /// Extends a `BinaryHeap` with ordered elements from an iterator.
    #[rils_source_impl]
    impl<T: core::cmp::Ord> core::iter::Extend<T> for core::collections::BinaryHeap<T> {
        fn extend<I: core::iter::IntoIterator<Item = T>>(&mut self, iter: I) {
            for item in iter {
                self.push(item);
            }
        }
    }

    /// Extends an owned `string` with characters from an iterator.
    #[rils_source_impl]
    impl core::iter::Extend<char> for string {
        fn extend<I: core::iter::IntoIterator<Item = char>>(&mut self, iter: I) {
            for ch in iter {
                self.push(ch);
            }
        }
    }

    /// Extends an owned `string` with string slices from an iterator.
    #[rils_source_impl]
    impl core::iter::Extend<&str> for string {
        fn extend<I: core::iter::IntoIterator<Item = &str>>(&mut self, iter: I) {
            for part in iter {
                self.push_str(part);
            }
        }
    }

    /// Extends an owned `string` with owned strings from an iterator.
    #[rils_source_impl]
    impl core::iter::Extend<string> for string {
        fn extend<I: core::iter::IntoIterator<Item = string>>(&mut self, iter: I) {
            for part in iter {
                self.push_str(part.as_str());
            }
        }
    }
}

pub use native::{Extend, FromIterator, IntoIterator, Iter, Iterator};
pub use sum::Sum;
