//! Existing sequence capabilities share the same checked call access as collections.
use super::{MutableAccess, SharedAccess};
use crate::storage::{
    Contiguous, SequenceCapacity, SequenceClone, SequenceDeque, SequenceExtend, SequenceReserve,
    SequenceStorage, SequenceSwap, SequenceTransfer, SequenceTruncate,
};
use rils_value::DynamicValue;

impl SequenceClone for SharedAccess<'_> {
    type CloneOutput = Result<Option<DynamicValue>, String>;
    fn front_cloned(&self) -> Self::CloneOutput {
        self.clone_boundary(false)
    }
    fn back_cloned(&self) -> Self::CloneOutput {
        self.clone_boundary(true)
    }
}
impl SharedAccess<'_> {
    fn clone_boundary(&self, back: bool) -> Result<Option<DynamicValue>, String> {
        let view = self.view.indexed()?;
        if view.is_empty() {
            return Ok(None);
        }
        self.services
            .clone_value(view.item(if back { view.len() - 1 } else { 0 })?)
            .map(Some)
    }
}

impl SequenceCapacity for SharedAccess<'_> {
    fn capacity(&self) -> usize {
        self.view
            .with_sequence_backend::<Contiguous, _>(|storage| Ok(storage.capacity()))
            .expect("validated contiguous sequence storage")
    }
}

impl<B: SequenceStorage> SequenceReserve for MutableAccess<'_, B> {
    type ReserveOutput = Result<(), String>;
    fn reserve(&mut self, additional: usize) -> Self::ReserveOutput {
        self.with_backend(|storage| storage.reserve(additional))
    }
}

impl<B: SequenceStorage> SequenceSwap for MutableAccess<'_, B> {
    type SwapOutput = Result<(), String>;
    fn swap(&mut self, a: usize, b: usize) -> Self::SwapOutput {
        self.with_backend(|storage| storage.swap(a, b))
    }
}

impl<B: SequenceStorage> SequenceTruncate for MutableAccess<'_, B> {
    type TruncateOutput = Result<(), String>;
    fn truncate(&mut self, length: usize) -> Self::TruncateOutput {
        self.with_backend(|storage| storage.truncate(length))
    }
}

impl<B: SequenceStorage> SequenceTransfer<DynamicValue> for MutableAccess<'_, B> {
    type WriteOutput = Result<(), String>;
    type TakeOutput = Result<DynamicValue, String>;
    type PopOutput = Result<Option<DynamicValue>, String>;
    fn push(&mut self, value: DynamicValue) -> Self::WriteOutput {
        self.insert_value(None, value)
    }
    fn insert(&mut self, index: usize, value: DynamicValue) -> Self::WriteOutput {
        self.insert_value(Some(index), value)
    }
    fn pop(&mut self) -> Self::PopOutput {
        self.with_backend(|storage| {
            if storage.is_empty() {
                Ok(None)
            } else {
                storage.remove(storage.len() - 1).map(Some)
            }
        })
    }
    fn remove(&mut self, index: usize) -> Self::TakeOutput {
        self.with_backend(|storage| storage.remove(index))
    }
    fn swap_remove(&mut self, index: usize) -> Self::TakeOutput {
        self.with_backend(|storage| storage.swap_remove(index))
    }
}

impl<B: SequenceStorage> MutableAccess<'_, B> {
    fn insert_value(&mut self, index: Option<usize>, value: DynamicValue) -> Result<(), String> {
        self.view.with_sequence_backend(|storage: &mut B| {
            let index = index.unwrap_or_else(|| storage.len());
            storage.insert(index, value)?;
            if let Some(observe) = self.after_insert {
                observe(storage.item(index)?)?;
            }
            Ok(())
        })
    }
}

impl<B: SequenceStorage> SequenceDeque<DynamicValue> for MutableAccess<'_, B> {
    type WriteOutput = Result<(), String>;
    type PopOutput = Result<Option<DynamicValue>, String>;
    fn push_front(&mut self, value: DynamicValue) -> Self::WriteOutput {
        SequenceTransfer::insert(self, 0, value)
    }
    fn push_back(&mut self, value: DynamicValue) -> Self::WriteOutput {
        SequenceTransfer::push(self, value)
    }
    fn pop_front(&mut self) -> Self::PopOutput {
        self.with_backend(|storage| {
            if storage.is_empty() {
                Ok(None)
            } else {
                storage.remove(0).map(Some)
            }
        })
    }
    fn pop_back(&mut self) -> Self::PopOutput {
        SequenceTransfer::pop(self)
    }
}

impl<B: SequenceStorage> SequenceExtend for MutableAccess<'_, B> {
    type ExtendOutput = Result<(), String>;
    fn extend(&mut self, mut source: Self) -> Self::ExtendOutput {
        if !self
            .view
            .view()
            .layout()?
            .compatible_with(source.view.view().layout()?.as_ref())
        {
            return Err("sequence element types do not match".into());
        }
        self.view.sequence_borrows()?.check_structural_mutation()?;
        let items = source.view.drain_sequence()?;
        for item in items {
            SequenceTransfer::push(self, item?)?;
        }
        Ok(())
    }
}
