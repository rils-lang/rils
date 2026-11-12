//! Short owned edits keep the original place and its lexical leases stable.

use std::{ptr, rc::Rc};

use super::{
    DropKind, DynamicLayout, DynamicPathStep, DynamicValue, DynamicValueMut, InitState,
    projection_path::ProjectionPath,
};

impl DynamicValue {
    /// Move this complete, unreferenced payload out, leaving a moved value with
    /// the same layout. The empty source rejects reads and owns no destructor.
    ///
    /// A declaration's checked conversion can use this inside `with_edit`, but
    /// must put its valid converted receiver back before the edit guard ends.
    pub fn take_owned(&mut self) -> Result<Self, String> {
        self.ensure_initialized()?;
        if self.view().is_partially_moved()? {
            return Err("cannot take a partially moved native value".into());
        }
        if self.has_active_references()? {
            return Err("cannot take a referenced native value".into());
        }
        let empty = Self::uninitialized(self.layout_handle());
        Ok(std::mem::replace(self, empty))
    }
}

impl DynamicValueMut<'_> {
    /// Temporarily transfer this place's payload to an owned edit buffer.
    ///
    /// The place retains its layout and lexical leases but is marked moved until
    /// the edit ends. Equal-place references may coexist; live child references
    /// and partially moved inputs reject the operation before ownership moves.
    /// No language-level placeholder or implicit Clone is needed.
    ///
    /// Returning an error from `edit` still restores its current payload. The
    /// same restoration runs during unwinding when that payload remains valid.
    /// Converters must restore a same-layout initialized value before returning
    /// or unwinding: this primitive does not make arbitrary consuming conversions
    /// recoverable. An incompatible, moved or newly referenced edit buffer is
    /// never copied back. Normal completion reports an error; on unwind the
    /// original place remains moved and the buffer is dropped by its own layout.
    pub fn with_edit<R>(&mut self, edit: impl FnOnce(&mut DynamicValue) -> R) -> Result<R, String> {
        self.root.check_path_write(&self.path, true)?;
        if self.view().is_partially_moved()? {
            return Err("cannot edit a partially moved native value".into());
        }
        edit_path(self.root, &self.path, edit)
    }
}

fn edit_path<R>(
    root: &mut DynamicValue,
    path: &[DynamicPathStep],
    edit: impl FnOnce(&mut DynamicValue) -> R,
) -> Result<R, String> {
    // Resolve sequence ownership before making a slot empty. A backend need not
    // permit projecting an empty slot again when the guard restores its payload.
    if let Some((position, DynamicPathStep::Index(index))) = path
        .iter()
        .enumerate()
        .find(|(_, step)| matches!(step, DynamicPathStep::Index(_)))
    {
        let (pointer, layout) = root.project(&path[..position])?;
        let DropKind::Sequence { backend, .. } = &layout.drop_kind else {
            return Err("native indexed edit requires sequence storage".into());
        };
        // SAFETY: the checked descriptor identifies this backend. The exclusive
        // root borrow is retained for the whole operation, including restoration.
        let storage = unsafe { backend.mutable(pointer.cast_mut()) };
        if position + 1 == path.len() {
            storage.borrows().check_element_write(*index)?;
        }
        let mut item = storage.item_mut(*index)?;
        item.path.extend_from_slice(&path[position + 1..]);
        return item.with_edit(edit);
    }

    let (pointer, layout) = root.project(path)?;
    let path = ProjectionPath::from(path);
    let mut value = DynamicValue::uninitialized(layout.clone());
    value.state = root.state.replace(&path, InitState::Empty);
    // SAFETY: the source range was validated and its ownership was revoked.
    // The fresh edit buffer has exactly the same allocation layout.
    unsafe {
        ptr::copy_nonoverlapping(pointer, value.storage.pointer_mut(), layout.layout.size());
    }
    let mut guard = EditGuard {
        root,
        path,
        pointer: pointer.cast_mut(),
        layout,
        value,
        finished: false,
    };
    let result = edit(&mut guard.value);
    guard.finish()?;
    Ok(result)
}

struct EditGuard<'a> {
    root: &'a mut DynamicValue,
    path: ProjectionPath,
    // Only valid while `root` is exclusively borrowed by this guard. Neither
    // this address nor the original owner is exposed to the edit callback.
    pointer: *mut u8,
    layout: Rc<DynamicLayout>,
    value: DynamicValue,
    finished: bool,
}

impl EditGuard<'_> {
    fn finish(&mut self) -> Result<(), String> {
        // A failed restoration leaves the source moved. Drop must not retry or
        // interpret incompatible bytes according to the original descriptor.
        self.finished = true;
        if !self.layout.compatible_with(self.value.descriptor()) {
            return Err("native edit returned a different layout".into());
        }
        self.value.ensure_initialized()?;
        if self.value.has_active_references()? {
            return Err("cannot restore a referenced native edit buffer".into());
        }
        // SAFETY: the guard has retained the exclusive source borrow. Its
        // address and layout cannot change, and no source bytes are live. The
        // checked buffer transfers sole ownership back to that exact range.
        unsafe {
            ptr::copy_nonoverlapping(
                self.value.storage.pointer(),
                self.pointer,
                self.layout.layout.size(),
            );
        }
        let state = std::mem::replace(&mut self.value.state, InitState::Empty);
        self.root.state.replace(&self.path, state);
        Ok(())
    }
}

impl Drop for EditGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.finish();
        }
    }
}
