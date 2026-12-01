//! The standard library's shared contiguous-storage operations.
use super::{Contiguous, SequenceStorage};
use rils_value::SequenceBackend;
use rils_value::{DynamicValue, DynamicValueMut};

/// Convenience access for standard-library handlers using the declared
/// contiguous backend. Other declarations use their selected typed backend.
pub trait SequenceMutation {
    fn with_contiguous<R>(
        &mut self,
        callback: impl FnOnce(&mut Contiguous) -> Result<R, String>,
    ) -> Result<R, String>;
    fn push_sequence_item(&mut self, value: DynamicValue) -> Result<(), String> {
        self.with_contiguous(|storage| storage.insert(storage.len(), value))
    }
    fn push_sequence_front(&mut self, value: DynamicValue) -> Result<(), String> {
        self.insert_sequence_item(0, value)
    }
    fn insert_sequence_item(&mut self, index: usize, value: DynamicValue) -> Result<(), String> {
        self.with_contiguous(|storage| storage.insert(index, value))
    }
    fn take_sequence_item(&mut self, index: usize) -> Result<DynamicValue, String> {
        self.with_contiguous(|storage| storage.remove(index))
    }
    fn swap_remove_sequence_item(&mut self, index: usize) -> Result<DynamicValue, String> {
        self.with_contiguous(|storage| storage.swap_remove(index))
    }
    fn truncate_sequence(&mut self, length: usize) -> Result<(), String> {
        self.with_contiguous(|storage| storage.truncate(length))
    }
    fn clear_sequence(&mut self) -> Result<(), String> {
        self.truncate_sequence(0)
    }
    fn swap_sequence_items(&mut self, left: usize, right: usize) -> Result<(), String> {
        self.with_contiguous(|storage| storage.swap(left, right))
    }
}

impl SequenceMutation for DynamicValueMut<'_> {
    fn with_contiguous<R>(
        &mut self,
        callback: impl FnOnce(&mut Contiguous) -> Result<R, String>,
    ) -> Result<R, String> {
        self.with_sequence_backend(callback)
    }
}
impl SequenceMutation for DynamicValue {
    fn with_contiguous<R>(
        &mut self,
        callback: impl FnOnce(&mut Contiguous) -> Result<R, String>,
    ) -> Result<R, String> {
        self.view_mut().with_sequence_backend(callback)
    }
}
