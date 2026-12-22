//! Growable owned sequence backed by Rust's Vec.

use rils_stdlib_macros::decl_rils;

#[decl_rils(core::collections)]
mod native {
    use ::core::hash::{Hash, Hasher};

    /// A growable owned sequence.
    #[rils_struct]
    #[repr(transparent)]
    pub struct Vec<
        T,
        #[rils_storage(sequence, rils_stdlib::stdlib::collections::vector::Vec, backend = rils_stdlib::storage::Contiguous)] S = std::vec::Vec<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> Vec<T, S> {
        /// Wrap a storage backend without converting or copying its elements.
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }

    #[rils_impl]
    impl<T: PartialEq, S: PartialEq> PartialEq for Vec<T, S> {
        /// Compares elements in sequence order.
        #[rils_sequence_context(rils_stdlib::stdlib::comparison::context::sequence_eq)]
        fn eq(&self, other: &Self) -> bool {
            self.0 == other.0
        }
    }

    #[rils_impl]
    impl<T: Eq, S: Eq> Eq for Vec<T, S> {}

    #[rils_impl]
    impl<T: Clone, S: Clone> Clone for Vec<T, S> {
        /// Clones every element into a new Vec.
        #[rils_context(rils_stdlib::stdlib::clone::context::clone)]
        fn clone(&self) -> Self {
            Self::with_storage(self.0.clone())
        }
    }

    #[rils_impl]
    impl<T: Hash, S: Hash> Hash for Vec<T, S> {
        /// Feeds the length and each element into the supplied hashing state.
        #[rils_context(rils_stdlib::stdlib::hash::context::hash)]
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.0.hash(state);
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceRead> Vec<T, S> {
        /// Returns the element count.
        #[export_rils]
        pub fn len(&self) -> usize {
            self.0.len()
        }

        /// Returns true when the Vec has no elements.
        #[export_rils]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceCapacity> Vec<T, S> {
        /// Returns the number of elements the Vec can hold without reallocating.
        #[export_rils]
        pub fn capacity(&self) -> usize {
            self.0.capacity()
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceReserve> Vec<T, S> {
        /// Reserves capacity for at least `additional` more elements.
        #[export_rils]
        #[rils_return(())]
        pub fn reserve(&mut self, additional: usize) -> S::ReserveOutput {
            self.0.reserve(additional)
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceSwap> Vec<T, S> {
        /// Swaps two elements in the Vec by index.
        #[export_rils]
        #[rils_return(())]
        pub fn swap(&mut self, a: usize, b: usize) -> S::SwapOutput {
            self.0.swap(a, b)
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceTruncate> Vec<T, S> {
        /// Removes all elements.
        #[export_rils]
        #[rils_return(())]
        pub fn clear(&mut self) -> S::TruncateOutput {
            self.truncate(0)
        }

        /// Shortens the Vec to at most the supplied length.
        #[export_rils]
        #[rils_return(())]
        pub fn truncate(&mut self, length: usize) -> S::TruncateOutput {
            self.0.truncate(length)
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceTransfer<T>> Vec<T, S> {
        /// Appends one element.
        #[export_rils]
        #[rils_return(())]
        pub fn push(&mut self, value: T) -> S::WriteOutput {
            self.0.push(value)
        }

        /// Removes and returns the last element.
        #[export_rils]
        #[rils_return(Option<T>)]
        pub fn pop(&mut self) -> S::PopOutput {
            self.0.pop()
        }

        /// Inserts an element at the supplied index.
        #[export_rils]
        #[rils_return(())]
        pub fn insert(&mut self, index: usize, value: T) -> S::WriteOutput {
            self.0.insert(index, value)
        }

        /// Removes and returns the element at the supplied index.
        #[export_rils]
        #[rils_return(T)]
        pub fn remove(&mut self, index: usize) -> S::TakeOutput {
            self.0.remove(index)
        }

        /// Removes an element by replacing it with the final element.
        #[export_rils]
        #[rils_return(T)]
        pub fn swap_remove(&mut self, index: usize) -> S::TakeOutput {
            self.0.swap_remove(index)
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceExtend> Vec<T, S> {
        /// Moves every element from another Vec into this Vec.
        pub fn extend(&mut self, other: Self) -> S::ExtendOutput {
            self.0.extend(other.0)
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceIter> Vec<T, S> {
        /// Borrows each element without consuming the Vec.
        #[export_rils]
        #[rils_return(Iter<&T>)]
        pub fn iter(&self) -> S::IterOutput<'_> {
            self.0.iter()
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceIterMut> Vec<T, S> {
        /// Mutably borrows each element without consuming the Vec.
        #[export_rils]
        #[rils_return(Iter<&mut T>)]
        pub fn iter_mut(&mut self) -> S::IterMutOutput<'_> {
            self.0.iter_mut()
        }
    }

    impl<T> std::ops::Deref for Vec<T> {
        type Target = std::vec::Vec<T>;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl<T> std::ops::DerefMut for Vec<T> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.0
        }
    }

    #[rils_impl]
    impl<T, S: rils_stdlib::storage::SequenceNew> Default for Vec<T, S> {
        /// Creates an empty collection without constructing any elements.
        fn default() -> Self {
            Self::new()
        }
    }

    impl<T> From<std::vec::Vec<T>> for Vec<T> {
        fn from(values: std::vec::Vec<T>) -> Self {
            Self::with_storage(values)
        }
    }

    impl<T, const N: usize> From<[T; N]> for Vec<T> {
        fn from(values: [T; N]) -> Self {
            Self::with_storage(std::vec::Vec::from(values))
        }
    }

    #[rils_impl]
    impl<T, S: rils_stdlib::storage::SequenceIntoIter> IntoIterator for Vec<T, S> {
        #[rils_associated(T)]
        type Item = S::Item;
        #[rils_associated(Iter<T>)]
        type IntoIter = S::IntoIter;
        /// Consumes the Vec and creates an iterator.
        fn into_iter(self) -> Self::IntoIter {
            self.0.into_iter()
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceFromArray<T>> Vec<T, S> {
        /// Creates a Vec from an owned array.
        pub fn from<const N: usize>(
            values: S::Array<N>,
        ) -> <S::Array<N> as rils_stdlib::storage::ArrayInput>::Output<Self> {
            rils_stdlib::storage::ArrayInput::build(values, Self::with_storage)
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceNew> Vec<T, S> {
        /// Creates an empty Vec.
        #[export_rils]
        pub fn new() -> Self {
            Self::with_storage(S::new())
        }
    }
    impl<T, S: rils_stdlib::storage::SequenceWithCapacity> Vec<T, S> {
        /// Creates an empty Vec with at least the specified capacity.
        #[export_rils]
        pub fn with_capacity(capacity: usize) -> Self {
            Self::with_storage(S::with_capacity(capacity))
        }
    }
    impl<T, S> Vec<T, S> {
        /// Returns the owned storage to a native runtime adapter.
        pub fn into_storage(self) -> S {
            self.0
        }
    }
    impl<T> Vec<T> {
        /// Returns the default Rust storage.
        pub fn into_inner(self) -> std::vec::Vec<T> {
            self.0
        }
    }

    impl<T, S: rils_stdlib::storage::SequenceSearch<T>> Vec<T, S> {
        /// Returns true when an equal element is present.
        #[export_rils]
        #[rils_where(T: core::cmp::PartialEq)]
        #[rils_sequence_context(rils_stdlib::storage::search_contains)]
        #[rils_return(bool)]
        pub fn contains(&self, value: &T) -> S::SearchOutput {
            self.0.contains(value)
        }
    }

    #[rils_source_impl]
    impl<T> core::collections::Vec<T> {
        /// Borrows the entire `Vec` as a shared slice `&[T]`.
        fn as_slice(&self) -> &[T] {
            self
        }

        /// Mutably borrows the entire `Vec` as a slice `&mut [T]`.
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

        /// Returns the first element and the rest of the `Vec` as a slice, or `None` if empty.
        fn split_first(&self) -> core::option::Option<(&T, &[T])> {
            self.as_slice().split_first()
        }

        /// Returns the last element and all preceding elements as a slice, or `None` if empty.
        fn split_last(&self) -> core::option::Option<(&T, &[T])> {
            self.as_slice().split_last()
        }

        /// Divides the `Vec` into two slices at `mid`.
        fn split_at(&self, mid: usize) -> (&[T], &[T]) {
            self.as_slice().split_at(mid)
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

        /// Reverses the order of elements in place.
        fn reverse(&mut self) {
            let mut left = 0usize;
            let mut right = self.len();
            while left + 1usize < right {
                right = right - 1usize;
                self.swap(left, right);
                left = left + 1usize;
            }
        }

        /// Retains only the elements specified by `predicate`, preserving order.
        fn retain<F: core::ops::FnMut<(&T,), bool>>(&mut self, predicate: F) {
            let len = self.len();
            let mut write = 0usize;
            let mut read = 0usize;
            while read < len {
                if predicate(&self[read]) {
                    if write != read {
                        self.swap(write, read);
                    }
                    write = write + 1usize;
                }
                read = read + 1usize;
            }
            self.truncate(write);
        }

        /// Stably sorts the `Vec` in place with a comparator function.
        fn sort_by<F: core::ops::FnMut<(&T, &T), core::cmp::Ordering>>(&mut self, compare: F) {
            let len = self.len();
            if len <= 1usize {
                return;
            }
            let run = 16usize;
            let mut start = 0usize;
            while start < len {
                let mut end = start + run;
                if end > len {
                    end = len;
                }
                let mut i = start + 1usize;
                while i < end {
                    let mut j = i;
                    while j > start {
                        let gt = match compare(&self[j - 1usize], &self[j]) {
                            core::cmp::Ordering::Greater => true,
                            _ => false,
                        };
                        if gt {
                            self.swap(j - 1usize, j);
                            j = j - 1usize;
                        } else {
                            break;
                        }
                    }
                    i = i + 1usize;
                }
                start = end;
            }
            let mut width = run;
            let mut tasks: core::collections::Vec<(usize, usize, usize)> =
                core::collections::Vec::new();
            while width < len {
                let mut left = 0usize;
                while left < len {
                    let mid = left + width;
                    if mid >= len {
                        break;
                    }
                    let mut right = mid + width;
                    if right > len {
                        right = len;
                    }
                    tasks.push((left, mid, right));
                    while !tasks.is_empty() {
                        let (lo, m, hi) = tasks.pop().unwrap();
                        if lo >= m || m >= hi {
                            continue;
                        }
                        let need_merge = match compare(&self[m - 1usize], &self[m]) {
                            core::cmp::Ordering::Greater => true,
                            _ => false,
                        };
                        if !need_merge {
                            continue;
                        }
                        if m - lo == 1usize && hi - m == 1usize {
                            self.swap(lo, m);
                            continue;
                        }
                        let mut rot_a = 0usize;
                        let mut rot_b = 0usize;
                        let mut rot_c = 0usize;
                        if m - lo >= hi - m {
                            let p = lo + (m - lo) / 2usize;
                            let mut bl = m;
                            let mut br = hi;
                            while bl < br {
                                let bm = bl + (br - bl) / 2usize;
                                let gt = match compare(&self[p], &self[bm]) {
                                    core::cmp::Ordering::Greater => true,
                                    _ => false,
                                };
                                if gt {
                                    bl = bm + 1usize;
                                } else {
                                    br = bm;
                                }
                            }
                            let q = bl;
                            if q > m {
                                rot_a = p;
                                rot_b = m;
                                rot_c = q;
                            }
                            let new_p = p + (q - m);
                            tasks.push((new_p + 1usize, q, hi));
                            tasks.push((lo, p, new_p));
                        } else {
                            let q = m + (hi - m) / 2usize;
                            let mut bl = lo;
                            let mut br = m;
                            while bl < br {
                                let bm = bl + (br - bl) / 2usize;
                                let gt = match compare(&self[bm], &self[q]) {
                                    core::cmp::Ordering::Greater => true,
                                    _ => false,
                                };
                                if gt {
                                    br = bm;
                                } else {
                                    bl = bm + 1usize;
                                }
                            }
                            let p = bl;
                            let q1 = q + 1usize;
                            if p < m {
                                rot_a = p;
                                rot_b = m;
                                rot_c = q1;
                            }
                            let new_q = p + (q - m);
                            tasks.push((new_q + 1usize, q1, hi));
                            tasks.push((lo, p, new_q));
                        }
                        if rot_a < rot_b && rot_b < rot_c {
                            let segs = [(rot_a, rot_b), (rot_b, rot_c), (rot_a, rot_c)];
                            let mut s = 0usize;
                            while s < 3usize {
                                let (mut a, mut b) = segs[s];
                                while a + 1usize < b {
                                    b = b - 1usize;
                                    self.swap(a, b);
                                    a = a + 1usize;
                                }
                                s = s + 1usize;
                            }
                        }
                    }
                    left = right;
                }
                width = width * 2usize;
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::cmp::Ord> core::collections::Vec<T> {
        /// Stably sorts the `Vec` in place using the element type's `Ord` implementation.
        fn sort(&mut self) {
            let len = self.len();
            if len <= 1usize {
                return;
            }
            let run = 16usize;
            let mut start = 0usize;
            while start < len {
                let mut end = start + run;
                if end > len {
                    end = len;
                }
                let mut i = start + 1usize;
                while i < end {
                    let mut j = i;
                    while j > start {
                        let gt = match core::cmp::Ord::cmp(&self[j - 1usize], &self[j]) {
                            core::cmp::Ordering::Greater => true,
                            _ => false,
                        };
                        if gt {
                            self.swap(j - 1usize, j);
                            j = j - 1usize;
                        } else {
                            break;
                        }
                    }
                    i = i + 1usize;
                }
                start = end;
            }
            let mut width = run;
            let mut tasks: core::collections::Vec<(usize, usize, usize)> =
                core::collections::Vec::new();
            while width < len {
                let mut left = 0usize;
                while left < len {
                    let mid = left + width;
                    if mid >= len {
                        break;
                    }
                    let mut right = mid + width;
                    if right > len {
                        right = len;
                    }
                    tasks.push((left, mid, right));
                    while !tasks.is_empty() {
                        let (lo, m, hi) = tasks.pop().unwrap();
                        if lo >= m || m >= hi {
                            continue;
                        }
                        let need_merge = match core::cmp::Ord::cmp(&self[m - 1usize], &self[m]) {
                            core::cmp::Ordering::Greater => true,
                            _ => false,
                        };
                        if !need_merge {
                            continue;
                        }
                        if m - lo == 1usize && hi - m == 1usize {
                            self.swap(lo, m);
                            continue;
                        }
                        let mut rot_a = 0usize;
                        let mut rot_b = 0usize;
                        let mut rot_c = 0usize;
                        if m - lo >= hi - m {
                            let p = lo + (m - lo) / 2usize;
                            let mut bl = m;
                            let mut br = hi;
                            while bl < br {
                                let bm = bl + (br - bl) / 2usize;
                                let gt = match core::cmp::Ord::cmp(&self[p], &self[bm]) {
                                    core::cmp::Ordering::Greater => true,
                                    _ => false,
                                };
                                if gt {
                                    bl = bm + 1usize;
                                } else {
                                    br = bm;
                                }
                            }
                            let q = bl;
                            if q > m {
                                rot_a = p;
                                rot_b = m;
                                rot_c = q;
                            }
                            let new_p = p + (q - m);
                            tasks.push((new_p + 1usize, q, hi));
                            tasks.push((lo, p, new_p));
                        } else {
                            let q = m + (hi - m) / 2usize;
                            let mut bl = lo;
                            let mut br = m;
                            while bl < br {
                                let bm = bl + (br - bl) / 2usize;
                                let gt = match core::cmp::Ord::cmp(&self[bm], &self[q]) {
                                    core::cmp::Ordering::Greater => true,
                                    _ => false,
                                };
                                if gt {
                                    br = bm;
                                } else {
                                    bl = bm + 1usize;
                                }
                            }
                            let p = bl;
                            let q1 = q + 1usize;
                            if p < m {
                                rot_a = p;
                                rot_b = m;
                                rot_c = q1;
                            }
                            let new_q = p + (q - m);
                            tasks.push((new_q + 1usize, q1, hi));
                            tasks.push((lo, p, new_q));
                        }
                        if rot_a < rot_b && rot_b < rot_c {
                            let segs = [(rot_a, rot_b), (rot_b, rot_c), (rot_a, rot_c)];
                            let mut s = 0usize;
                            while s < 3usize {
                                let (mut a, mut b) = segs[s];
                                while a + 1usize < b {
                                    b = b - 1usize;
                                    self.swap(a, b);
                                    a = a + 1usize;
                                }
                                s = s + 1usize;
                            }
                        }
                    }
                    left = right;
                }
                width = width * 2usize;
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::cmp::PartialEq> core::collections::Vec<T> {
        /// Removes consecutive repeated elements in place.
        fn dedup(&mut self) {
            let len = self.len();
            if len <= 1usize {
                return;
            }
            let mut write = 1usize;
            let mut read = 1usize;
            while read < len {
                if !core::cmp::PartialEq::eq(&self[read], &self[write - 1usize]) {
                    if write != read {
                        self.swap(write, read);
                    }
                    write = write + 1usize;
                }
                read = read + 1usize;
            }
            self.truncate(write);
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Clone> core::collections::Vec<T> {
        /// Resizes the `Vec` in place so that its length equals `new_len`, filling with clones of `value`.
        fn resize(&mut self, new_len: usize, value: T) {
            let len = self.len();
            if new_len <= len {
                self.truncate(new_len);
            } else {
                let needed = new_len - len;
                self.reserve(needed);
                let mut remaining = needed;
                while remaining > 1usize {
                    self.push(core::clone::Clone::clone(&value));
                    remaining = remaining - 1usize;
                }
                self.push(value);
            }
        }
    }

    #[rils_source_impl]
    impl core::collections::Vec<string> {
        /// Flattens a `Vec<string>` into a single `string`, placing `separator` between elements.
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
    impl core::collections::Vec<&str> {
        /// Flattens a `Vec<&str>` into a single `string`, placing `separator` between elements.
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
    impl<T> core::iter::IntoIterator for &core::collections::Vec<T> {
        type Item = &T;
        type IntoIter = core::iter::Iter<&T>;
        /// Borrows each element of the vector as an iterator.
        fn into_iter(self) -> core::iter::Iter<&T> {
            self.iter()
        }
    }

    #[rils_source_impl]
    impl<T> core::iter::IntoIterator for &mut core::collections::Vec<T> {
        type Item = &mut T;
        type IntoIter = core::iter::Iter<&mut T>;
        /// Mutably borrows each element of the vector as an iterator.
        fn into_iter(self) -> core::iter::Iter<&mut T> {
            self.iter_mut()
        }
    }
}

pub use native::Vec;

impl<T: crate::native::bridge::NativeOutput> crate::native::bridge::NativeOutput
    for std::vec::Vec<T>
{
    fn output_type() -> crate::Type {
        crate::Type::Named {
            name: "Vec".into(),
            arguments: vec![T::output_type()],
        }
    }
    fn register(
        context: &impl rils_stdlib::native::bridge::OutputContext,
    ) -> std::result::Result<(), std::string::String> {
        context.register::<T>()?;
        Ok(())
    }
    fn prepare(
        context: &impl crate::native::bridge::OutputContext,
    ) -> Result<crate::native::bridge::OutputPlan<Self>, String> {
        let item = context.plan::<T>()?;
        let layout = context.layout(&Self::output_type())?;
        Ok(crate::native::bridge::OutputPlan::new(
            layout,
            move |values: Self, layout| {
                let values = values
                    .into_iter()
                    .map(|value| item.encode(value))
                    .collect::<Result<_, _>>()?;
                rils_value::DynamicValue::sequence(layout, values)
            },
        ))
    }
}

pub fn is_native_vec(ty: &rils_syntax::Type) -> bool {
    vec_layout::matches(ty)
}

#[path = "vector/format.rs"]
mod native_format;

pub const NATIVE_FORMAT_VEC: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| is_native_vec(layout.rils_type()) && layout.is_sequence(),
        native_format::format,
    )
    .with_capability(|ty, kind| {
        use rils_syntax::{Type, format::FormatKind};
        if kind != FormatKind::Debug {
            return None;
        }
        match ty {
            Type::Named { name, arguments } if name == "Vec" && arguments.len() == 1 => {
                Some(arguments.clone())
            }
            _ => None,
        }
    });

#[path = "vector/equality.rs"]
mod native_equality;

pub const NATIVE_EQUALITY_VEC: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::view(
        |layout| is_native_vec(layout.rils_type()) && layout.is_sequence(),
        native_equality::equal,
    );

impl<T: crate::native::bridge::NativeInput> crate::native::bridge::NativeInput
    for std::vec::Vec<T>
{
    fn input_type() -> crate::Type {
        crate::Type::Named {
            name: "Vec".into(),
            arguments: vec![T::input_type()],
        }
    }
    fn decode(
        mut value: rils_value::DynamicValue,
    ) -> std::result::Result<Self, std::string::String> {
        crate::native::bridge::check_input::<Self>(&value)?;
        value
            .drain_sequence()?
            .map(|value| T::decode(value?))
            .collect()
    }
}
