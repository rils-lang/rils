//! Mutable access to a checked native projection. The owner remains in place.

use super::projection_path::ProjectionPath;
use super::{DropKind, DynamicPathStep, DynamicValue, DynamicValueRef};

/// A scoped mutable projection that cannot replace its layout or detach its owner.
pub struct DynamicValueMut<'a> {
    pub(super) root: &'a mut DynamicValue,
    pub(super) path: ProjectionPath,
}

impl DynamicValue {
    pub fn view_mut(&mut self) -> DynamicValueMut<'_> {
        DynamicValueMut {
            root: self,
            path: ProjectionPath::new(),
        }
    }

    pub fn view_path_mut(
        &mut self,
        path: &[DynamicPathStep],
    ) -> Result<DynamicValueMut<'_>, String> {
        self.project(path)?;
        Ok(DynamicValueMut {
            root: self,
            path: ProjectionPath::from(path),
        })
    }
}

impl DynamicValueMut<'_> {
    /// Continue a mutable projection without retaining a borrow of its parent view.
    pub fn into_project(mut self, step: DynamicPathStep) -> Result<Self, String> {
        self.path.push(step);
        self.root.project(&self.path)?;
        Ok(self)
    }

    /// Borrow a checked child projection for the duration of a storage operation.
    pub fn project(&mut self, step: DynamicPathStep) -> Result<DynamicValueMut<'_>, String> {
        let path = self.path.appended(step);
        self.root.project(&path)?;
        Ok(DynamicValueMut {
            root: self.root,
            path,
        })
    }

    /// Borrow the projected Rust leaf without moving or copying its bytes.
    pub fn with_rust_mut<T: 'static, R>(
        &mut self,
        callback: impl FnOnce(&mut T) -> R,
    ) -> Result<R, String> {
        self.root.with_path_mut(&self.path, callback)
    }

    /// Replace this projection with the same layout, transferring the previous
    /// payload. Root references retain their borrow ledger across replacement.
    pub fn replace_value(&mut self, value: DynamicValue) -> Result<DynamicValue, String> {
        if !self.view().layout()?.compatible_with(value.descriptor()) {
            return Err("native replacement has a different layout".into());
        }
        self.root
            .replace_path_reference(&self.path, value)?
            .ok_or("native projection was moved".into())
    }

    pub fn view(&self) -> DynamicValueRef<'_> {
        DynamicValueRef {
            root: self.root,
            path: self.path.clone(),
        }
    }

    pub fn sequence_len(&self) -> Result<usize, String> {
        self.view().sequence_len()
    }

    pub fn sequence_borrows(&self) -> Result<std::rc::Rc<super::SequenceBorrowLedger>, String> {
        self.view().sequence_borrows()
    }

    pub fn replace_sequence_item(
        &mut self,
        index: usize,
        item: DynamicValue,
    ) -> Result<DynamicValue, String> {
        let path = self.path.appended(super::DynamicPathStep::Index(index));
        self.root
            .replace_path_reference(&path, item)?
            .ok_or("native sequence item was moved".into())
    }

    pub fn drain_sequence(&mut self) -> Result<super::OwnedElements, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        let DropKind::Sequence { backend, .. } = &layout.drop_kind else {
            return Err("value is not a sequence".into());
        };
        let storage = unsafe { backend.mutable(pointer.cast_mut()) };
        storage.borrows().check_structural_mutation()?;
        storage.drain()
    }

    /// Borrow the declaration-selected header, with its exact Rust identity checked.
    pub fn with_sequence_backend<B: super::SequenceBackend, R>(
        &mut self,
        callback: impl FnOnce(&mut B) -> Result<R, String>,
    ) -> Result<R, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        let DropKind::Sequence { backend, .. } = &layout.drop_kind else {
            return Err("value is not a sequence".into());
        };
        if backend.identity != std::any::TypeId::of::<B>() {
            return Err("sequence backend differs from its declaration".into());
        }
        // SAFETY: the descriptor checked B, and this view retains the unique
        // temporary Rust borrow. Rils leases remain separate from this borrow.
        callback(unsafe { &mut *pointer.cast_mut().cast::<B>() })
    }
}
