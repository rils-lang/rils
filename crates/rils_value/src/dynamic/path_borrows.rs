//! Lexical native references retain checked paths, never pointers into bytes.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use super::{DropKind, DynamicPathStep, DynamicValue, DynamicValueRef, SequenceItemLease};

#[derive(Default)]
pub(super) struct PathBorrowLedger {
    entries: RefCell<Vec<PathBorrow>>,
}

struct PathBorrow {
    path: Vec<DynamicPathStep>,
    descendant: bool,
    count: Rc<Cell<usize>>,
}

/// Keeps every sequence traversed by a path stable until the reference drops.
/// Several mutable leases to the same path are intentionally allowed.
pub struct DynamicPathLease {
    count: Rc<Cell<usize>>,
    _sequences: Vec<SequenceItemLease>,
}

impl Drop for DynamicPathLease {
    fn drop(&mut self) {
        self.count.set(self.count.get() - 1);
    }
}

impl DynamicValue {
    pub fn reference_path(&self, path: &[DynamicPathStep]) -> Result<DynamicPathLease, String> {
        self.retain_path(path, false)
    }

    /// Retain a child stored behind an opaque owner at `path`. The child has
    /// its own storage and path, so the source cannot represent it as a byte
    /// projection. Replacing this source place through an equal-path reference
    /// must still be rejected until the child projection is released.
    pub fn reference_descendant(
        &self,
        path: &[DynamicPathStep],
    ) -> Result<DynamicPathLease, String> {
        self.retain_path(path, true)
    }

    fn retain_path(
        &self,
        path: &[DynamicPathStep],
        descendant: bool,
    ) -> Result<DynamicPathLease, String> {
        self.view_path(path)?;
        let mut sequences = Vec::new();
        for (position, step) in path.iter().enumerate() {
            if let DynamicPathStep::Index(index) = step {
                let ledger = self.view_path(&path[..position])?.sequence_borrows()?;
                sequences.push(ledger.reference(*index)?);
            }
        }
        let ledger = self
            .path_borrows
            .get_or_init(|| Rc::new(PathBorrowLedger::default()));
        let mut entries = ledger.entries.borrow_mut();
        entries.retain(|entry| entry.count.get() > 0);
        let count = if let Some(entry) = entries
            .iter()
            .find(|entry| entry.path == path && entry.descendant == descendant)
        {
            entry.count.clone()
        } else {
            let count = Rc::new(Cell::new(0usize));
            entries.push(PathBorrow {
                path: path.to_vec(),
                descendant,
                count: count.clone(),
            });
            count
        };
        count.set(
            count
                .get()
                .checked_add(1)
                .ok_or("too many native path references")?,
        );
        Ok(DynamicPathLease {
            count,
            _sequences: sequences,
        })
    }

    pub fn has_path_references(&self) -> bool {
        self.path_borrows.get().is_some_and(|ledger| {
            ledger
                .entries
                .borrow()
                .iter()
                .any(|entry| entry.count.get() > 0)
        })
    }

    /// Check leases to this place and its live structural children. Opaque Rust
    /// leaves are inspected by their registered child visitors in the runtime.
    pub fn has_active_references(&self) -> Result<bool, String> {
        self.ensure_initialized()?;
        Ok(self.has_path_references() || self.view().has_storage_references()?)
    }

    pub(super) fn check_path_move(&self, path: &[DynamicPathStep]) -> Result<(), String> {
        if self.path_borrows.get().is_some_and(|ledger| {
            ledger.entries.borrow().iter().any(|entry| {
                entry.count.get() > 0
                    && (entry.path.starts_with(path) || path.starts_with(&entry.path))
            })
        }) {
            return Err("cannot move a native field while it is referenced".into());
        }
        Ok(())
    }

    pub(super) fn check_path_write(
        &self,
        path: &[DynamicPathStep],
        through_reference: bool,
    ) -> Result<(), String> {
        if self.path_borrows.get().is_some_and(|ledger| {
            ledger.entries.borrow().iter().any(|entry| {
                entry.count.get() > 0
                    && entry.path.starts_with(path)
                    && (!through_reference || entry.descendant || entry.path.len() > path.len())
            })
        }) {
            return Err("cannot replace a native field while it is referenced".into());
        }
        // A backend projects slots of its allocation owner. Interpret the
        // remaining path relative to that owner's shared path ledger.
        if let Some((position, DynamicPathStep::Index(index))) = path
            .iter()
            .enumerate()
            .find(|(_, step)| matches!(step, DynamicPathStep::Index(_)))
        {
            let (pointer, layout) = self.project(&path[..position])?;
            let DropKind::Sequence { backend, .. } = &layout.drop_kind else {
                return Err("native indexed reference requires a sequence".into());
            };
            let storage = unsafe { backend.shared(pointer) };
            let view = storage.item(*index)?;
            let mut child_path = view.path;
            child_path.extend_from_slice(&path[position + 1..]);
            return view.root.check_path_write(&child_path, through_reference);
        }
        // A moved field can be initialized again. Its parent and layout will
        // be validated by the assignment; only live subtrees carry leases.
        if self.descriptor.has_sequence_children()
            && let Ok(view) = self.view_path(path)
            && view.has_storage_references()?
        {
            return Err("cannot replace native storage while a child is referenced".into());
        }
        Ok(())
    }
}

impl DynamicValueRef<'_> {
    pub(super) fn has_storage_references(&self) -> Result<bool, String> {
        let (pointer, layout, state) = self.root.project_slot(&self.path)?;
        if !layout.has_sequence_children() {
            return Ok(false);
        }
        match &layout.drop_kind {
            DropKind::Rust { .. } => Ok(false),
            DropKind::Option { .. } => {
                Ok(self.option_is_some()? && self.option_item()?.has_storage_references()?)
            }
            DropKind::Variant(_) => self.variant_payload()?.has_storage_references(),
            DropKind::Record(_) | DropKind::Array { .. } => {
                for index in 0..state.field_limit(layout.field_count().expect("inline aggregate")) {
                    // Moved fields own no payload and must not be traversed.
                    if state.child(super::DynamicPathStep::Field(index)).is_live()
                        && self.field(index)?.has_storage_references()?
                    {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            DropKind::Sequence { backend, .. } => {
                let storage = unsafe { backend.shared(pointer) };
                if storage.borrows().has_active() {
                    return Ok(true);
                }
                for index in 0..storage.len() {
                    let view = storage.item(index)?;
                    if view.root.has_path_references() || view.has_storage_references()? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }
}
