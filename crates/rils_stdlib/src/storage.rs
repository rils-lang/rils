//! Implementation-only storage capabilities used by standard-library method bodies.
mod construction;
mod contiguous;
mod mutation;
pub use construction::{
    ArrayInput, OwnedSequence, SequenceFromArray, SequenceNew, SequenceWithCapacity,
};
pub use contiguous::{Contiguous, SequenceStorage};
pub use mutation::SequenceMutation;

mod sum;
pub use sum::SumBranch;

mod slot;
pub use slot::{PendingSlotOutput, SlotBorrow, SlotCopy, SlotIntoInner, SlotNew, SlotReplace};

mod access;
mod structural;
pub use structural::StructuralSequence;
mod collections;
mod collections_native;
mod collections_rust;
pub mod hashed;
pub mod lookup;
pub mod ordered;
pub mod retain;
pub mod sequence_context;
pub use access::{EntrySchema, EntryShape, MutableAccess, NativeServices, SharedAccess};
pub use collections::*;

/// Policy selected by a collection's standard-library method body.
#[derive(Clone, Copy, Debug)]
pub enum KeyPolicy {
    Hash,
    Ordered,
}

/// Read-only sequence metadata. Element access and mutation are separate capabilities.
pub trait SequenceRead {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
impl<T> SequenceRead for std::vec::Vec<T> {
    fn len(&self) -> usize {
        std::vec::Vec::len(self)
    }
}
impl<T> SequenceRead for &[T] {
    fn len(&self) -> usize {
        <[T]>::len(self)
    }
}
impl SequenceRead for rils_value::IndexedView<'_> {
    fn len(&self) -> usize {
        rils_value::IndexedView::len(self)
    }
}

/// Read-only capacity reporting for growable contiguous sequences.
pub trait SequenceCapacity {
    fn capacity(&self) -> usize;
}
impl<T> SequenceCapacity for std::vec::Vec<T> {
    fn capacity(&self) -> usize {
        std::vec::Vec::capacity(self)
    }
}

/// Reserve capacity for at least `additional` more elements.
pub trait SequenceReserve {
    type ReserveOutput;
    fn reserve(&mut self, additional: usize) -> Self::ReserveOutput;
}
impl<T> SequenceReserve for std::vec::Vec<T> {
    type ReserveOutput = ();
    fn reserve(&mut self, additional: usize) {
        std::vec::Vec::reserve(self, additional);
    }
}

/// In-place swap of two sequence elements by index without moving out.
pub trait SequenceSwap {
    type SwapOutput;
    fn swap(&mut self, a: usize, b: usize) -> Self::SwapOutput;
}
impl<T> SequenceSwap for std::vec::Vec<T> {
    type SwapOutput = ();
    fn swap(&mut self, a: usize, b: usize) {
        self.as_mut_slice().swap(a, b);
    }
}

/// Discard a sequence suffix without exposing its element representation.
/// Backends retain their own mutation failure model.
pub trait SequenceTruncate {
    type TruncateOutput;
    fn truncate(&mut self, length: usize) -> Self::TruncateOutput;
}
impl<T> SequenceTruncate for std::vec::Vec<T> {
    type TruncateOutput = ();
    fn truncate(&mut self, length: usize) {
        std::vec::Vec::truncate(self, length);
    }
}
impl SequenceTruncate for rils_value::DynamicValueMut<'_> {
    type TruncateOutput = Result<(), String>;
    fn truncate(&mut self, length: usize) -> Self::TruncateOutput {
        self.truncate_sequence(length)
    }
}

mod transfer;
pub use transfer::SequenceTransfer;

mod search;
pub use search::{SequenceSearch, search_contains};

mod extend;
pub use extend::SequenceExtend;

mod iteration;
pub use iteration::{SequenceIntoIter, SequenceIter, SequenceIterMut};

mod deque;
pub use deque::SequenceDeque;
mod cloning;
pub use cloning::{CloningView, SequenceClone};

mod heap;
pub use heap::SequenceHeap;

/// Clear owned sequence storage without requiring a truncation operation.
pub trait SequenceClear {
    type ClearOutput;
    fn clear(&mut self) -> Self::ClearOutput;
}
impl SequenceClear for rils_value::DynamicValueMut<'_> {
    type ClearOutput = Result<(), String>;
    fn clear(&mut self) -> Self::ClearOutput {
        self.truncate_sequence(0)
    }
}
