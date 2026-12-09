//! Standard conversion traits (`From`, `Into`, `TryFrom`, `TryInto`) and
//! declaration-owned standard-library implementations.

use rils_stdlib_macros::decl_rils;

#[decl_rils(core::convert)]
mod native {
    /// Value-to-value infallible conversion into `Self` from `T`.
    #[rils_trait]
    pub trait From<T>: ::core::convert::From<T> {
        /// Performs the conversion.
        fn from(value: T) -> Self;
    }

    /// Value-to-value infallible conversion that consumes `self`.
    #[rils_trait]
    pub trait Into<T>: ::core::convert::Into<T> {
        /// Performs the conversion.
        fn into(self) -> T;
    }

    /// Simple and safe type conversion that may fail in a controlled way.
    #[rils_trait]
    pub trait TryFrom<T>: ::core::convert::TryFrom<T> {
        /// The type returned in the event of a conversion error.
        type Error;

        /// Performs the conversion.
        fn try_from(value: T) -> core::result::Result<Self, <Self as TryFrom<T>>::Error>;
    }

    /// An attempted conversion that consumes `self`, which may or may not be expensive.
    #[rils_trait]
    pub trait TryInto<T>: ::core::convert::TryInto<T> {
        /// The type returned in the event of a conversion error.
        type Error;

        /// Performs the conversion.
        fn try_into(self) -> core::result::Result<T, <Self as TryInto<T>>::Error>;
    }

    /// Every type converts infallibly from itself.
    #[rils_impl]
    impl<T> core::convert::From<T> for T {
        fn from(value: T) -> T {
            value
        }
    }

    /// `From<T> for U` implies `Into<U> for T`.
    #[rils_impl]
    impl<T, U: core::convert::From<T>> core::convert::Into<U> for T {
        fn into(self) -> U {
            <U as core::convert::From<T>>::from(self)
        }
    }

    /// `TryFrom<T> for U` implies `TryInto<U> for T`.
    #[rils_impl]
    impl<T, U: core::convert::TryFrom<T>> core::convert::TryInto<U> for T {
        type Error = <U as core::convert::TryFrom<T>>::Error;

        fn try_into(self) -> core::result::Result<U, <U as core::convert::TryFrom<T>>::Error> {
            <U as core::convert::TryFrom<T>>::try_from(self)
        }
    }

    /// Copies a string slice into a new owned string.
    #[rils_source_impl]
    impl core::convert::From<&str> for string {
        fn from(value: &str) -> string {
            value.to_string()
        }
    }

    /// Converts a single character into an owned string.
    #[rils_source_impl]
    impl core::convert::From<char> for string {
        fn from(value: char) -> string {
            let mut out = string::new();
            out.push(value);
            out
        }
    }

    /// Moves every element of an array into a new `Vec`.
    #[rils_source_impl]
    impl<T, const N: usize> core::convert::From<[T; N]> for core::collections::Vec<T> {
        fn from(values: [T; N]) -> core::collections::Vec<T> {
            let mut out = core::collections::Vec::new();
            for item in values {
                out.push(item);
            }
            out
        }
    }

    /// Clones every element of a slice into a new `Vec`.
    #[rils_source_impl]
    impl<T: core::clone::Clone> core::convert::From<&[T]> for core::collections::Vec<T> {
        fn from(values: &[T]) -> core::collections::Vec<T> {
            let mut out = core::collections::Vec::new();
            let mut index = 0usize;
            while index < values.len() {
                out.push(core::clone::Clone::clone(&values[index]));
                index = index + 1usize;
            }
            out
        }
    }

    /// Converts a `VecDeque` into a `Vec` in front-to-back order.
    #[rils_source_impl]
    impl<T> core::convert::From<core::collections::VecDeque<T>> for core::collections::Vec<T> {
        fn from(values: core::collections::VecDeque<T>) -> core::collections::Vec<T> {
            let mut out = core::collections::Vec::new();
            for item in values {
                out.push(item);
            }
            out
        }
    }

    /// Converts a `BinaryHeap` into a `Vec`.
    #[rils_source_impl]
    impl<T> core::convert::From<core::collections::BinaryHeap<T>> for core::collections::Vec<T> {
        fn from(values: core::collections::BinaryHeap<T>) -> core::collections::Vec<T> {
            let mut out = core::collections::Vec::new();
            for item in values {
                out.push(item);
            }
            out
        }
    }

    /// Moves every element of an array into a new `VecDeque`.
    #[rils_source_impl]
    impl<T, const N: usize> core::convert::From<[T; N]> for core::collections::VecDeque<T> {
        fn from(values: [T; N]) -> core::collections::VecDeque<T> {
            let mut out = core::collections::VecDeque::new();
            for item in values {
                out.push_back(item);
            }
            out
        }
    }

    /// Converts a `Vec` into a `VecDeque` preserving element order.
    #[rils_source_impl]
    impl<T> core::convert::From<core::collections::Vec<T>> for core::collections::VecDeque<T> {
        fn from(values: core::collections::Vec<T>) -> core::collections::VecDeque<T> {
            let mut out = core::collections::VecDeque::new();
            for item in values {
                out.push_back(item);
            }
            out
        }
    }

    /// Builds a `HashMap` from an array of key-value pairs.
    #[rils_source_impl]
    impl<K: core::cmp::Eq + core::hash::Hash, V, const N: usize> core::convert::From<[(K, V); N]>
        for core::collections::HashMap<K, V>
    {
        fn from(entries: [(K, V); N]) -> core::collections::HashMap<K, V> {
            let mut out = core::collections::HashMap::new();
            for (key, value) in entries {
                out.insert(key, value);
            }
            out
        }
    }

    /// Builds a `BTreeMap` from an array of key-value pairs.
    #[rils_source_impl]
    impl<K: core::cmp::Ord, V, const N: usize> core::convert::From<[(K, V); N]>
        for core::collections::BTreeMap<K, V>
    {
        fn from(entries: [(K, V); N]) -> core::collections::BTreeMap<K, V> {
            let mut out = core::collections::BTreeMap::new();
            for (key, value) in entries {
                out.insert(key, value);
            }
            out
        }
    }

    /// Builds a `HashSet` from an array of elements.
    #[rils_source_impl]
    impl<T: core::cmp::Eq + core::hash::Hash, const N: usize> core::convert::From<[T; N]>
        for core::collections::HashSet<T>
    {
        fn from(values: [T; N]) -> core::collections::HashSet<T> {
            let mut out = core::collections::HashSet::new();
            for item in values {
                out.insert(item);
            }
            out
        }
    }

    /// Builds a `BTreeSet` from an array of elements.
    #[rils_source_impl]
    impl<T: core::cmp::Ord, const N: usize> core::convert::From<[T; N]>
        for core::collections::BTreeSet<T>
    {
        fn from(values: [T; N]) -> core::collections::BTreeSet<T> {
            let mut out = core::collections::BTreeSet::new();
            for item in values {
                out.insert(item);
            }
            out
        }
    }

    /// Builds a `BinaryHeap` from an array of ordered elements.
    #[rils_source_impl]
    impl<T: core::cmp::Ord, const N: usize> core::convert::From<[T; N]>
        for core::collections::BinaryHeap<T>
    {
        fn from(values: [T; N]) -> core::collections::BinaryHeap<T> {
            let mut out = core::collections::BinaryHeap::new();
            for item in values {
                out.push(item);
            }
            out
        }
    }

    /// Builds a `BinaryHeap` from a `Vec` of ordered elements.
    #[rils_source_impl]
    impl<T: core::cmp::Ord> core::convert::From<core::collections::Vec<T>>
        for core::collections::BinaryHeap<T>
    {
        fn from(values: core::collections::Vec<T>) -> core::collections::BinaryHeap<T> {
            let mut out = core::collections::BinaryHeap::new();
            for item in values {
                out.push(item);
            }
            out
        }
    }

    /// Wraps a value in `Some`.
    #[rils_source_impl]
    impl<T> core::convert::From<T> for core::option::Option<T> {
        fn from(value: T) -> core::option::Option<T> {
            core::option::Some(value)
        }
    }

    /// Allocates a value in a `Box`.
    #[rils_source_impl]
    impl<T> core::convert::From<T> for core::Box<T> {
        fn from(value: T) -> core::Box<T> {
            core::Box::new(value)
        }
    }
}

pub use native::{From, Into, TryFrom, TryInto};
