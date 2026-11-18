//! Iterator adapters used by collection wrappers.

use rils_stdlib_macros::decl_rils;

mod output;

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
            let mut values = self.collect_vec();
            values.pop()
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
        /// Returns an iterator over at most the first n remaining items.
        fn take(self, count: usize) -> Iter<<Self as Iterator>::Item> {
            let mut iterator = self;
            let mut values = Vec::new();
            let mut remaining = count;
            while remaining > 0usize {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                values.push(item.unwrap());
                remaining = remaining - 1usize;
            }
            values.into_iter()
        }
        /// Returns an iterator after discarding the first n remaining items.
        fn skip(self, count: usize) -> Iter<<Self as Iterator>::Item> {
            let mut iterator = self;
            let mut skipped = 0usize;
            let mut values = Vec::new();
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                if skipped >= count {
                    values.push(item.unwrap());
                }
                skipped = skipped + 1usize;
            }
            values.into_iter()
        }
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
        /// Transforms every remaining item with the supplied function.
        fn map<U, F: FnMut<(<Self as Iterator>::Item,), U>>(self, transform: F) -> Iter<U> {
            let mut iterator = self;
            let mut values = Vec::new();
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                values.push(transform(item.unwrap()));
            }
            values.into_iter()
        }
        /// Keeps items for which the predicate returns true.
        fn filter<F: FnMut<(&<Self as Iterator>::Item,), bool>>(
            self,
            predicate: F,
        ) -> Iter<<Self as Iterator>::Item> {
            let mut iterator = self;
            let mut values = Vec::new();
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                if predicate(&value) {
                    values.push(value);
                }
            }
            values.into_iter()
        }
        /// Transforms and keeps items for which the function returns Some.
        fn filter_map<U, F: FnMut<(<Self as Iterator>::Item,), Option<U>>>(
            self,
            transform: F,
        ) -> Iter<U> {
            let mut iterator = self;
            let mut values = Vec::new();
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let mapped = transform(item.unwrap());
                if mapped.is_some() {
                    values.push(mapped.unwrap());
                }
            }
            values.into_iter()
        }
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
        fn any<F: FnMut<(<Self as Iterator>::Item,), bool>>(self, predicate: F) -> bool {
            let mut iterator = self;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    return false;
                }
                if predicate(item.unwrap()) {
                    return true;
                }
            }
        }
        /// Returns true when every item satisfies the predicate.
        fn all<F: FnMut<(<Self as Iterator>::Item,), bool>>(self, predicate: F) -> bool {
            let mut iterator = self;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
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
            self,
            predicate: F,
        ) -> Option<<Self as Iterator>::Item> {
            let mut iterator = self;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    return None;
                }
                let value = item.unwrap();
                if predicate(&value) {
                    return Some(value);
                }
            }
        }
        /// Returns the index of the first item satisfying the predicate.
        fn position<F: FnMut<(<Self as Iterator>::Item,), bool>>(
            self,
            predicate: F,
        ) -> Option<usize> {
            let mut iterator = self;
            let mut index = 0usize;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    return None;
                }
                if predicate(item.unwrap()) {
                    return Some(index);
                }
                index = index + 1usize;
            }
        }
        /// Yields each remaining item together with its zero-based index.
        fn enumerate(self) -> Iter<(usize, <Self as Iterator>::Item)> {
            let mut iterator = self;
            let mut values = Vec::new();
            let mut index = 0usize;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                values.push((index, item.unwrap()));
                index = index + 1usize;
            }
            values.into_iter()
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
}

pub use native::{IntoIterator, Iter, Iterator};
