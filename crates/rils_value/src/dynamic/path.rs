//! Checked access to leaves inside heterogeneous native compositions.

use std::{any::TypeId, ptr, rc::Rc};

use super::projection_path::ProjectionPath;
use super::{DropKind, DynamicLayout, DynamicValue, InitState};

/// One checked projection into a runtime-composed native value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DynamicPathStep {
    Field(usize),
    Some,
    Variant(usize),
    Index(usize),
}

/// A borrowed view of any native layout, including composed generic values.
/// It retains the owning value's borrow and never materializes an interpreter value.
#[derive(Clone)]
pub struct DynamicValueRef<'a> {
    pub(super) root: &'a DynamicValue,
    pub(super) path: ProjectionPath,
}

impl<'a> DynamicValueRef<'a> {
    /// Borrow the checked Rust leaf at this path without making an owned copy.
    pub fn leaf(&self) -> Result<crate::NativeLeafRef<'_>, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        let DropKind::Rust { type_id, .. } = &layout.drop_kind else {
            return Err(format!("{} is not a Rust leaf", layout.rils_type()));
        };
        // SAFETY: project checks every tag and initialized field. The view's
        // immutable root borrow keeps this exact Rust layout alive.
        Ok(
            unsafe {
                crate::NativeLeafRef::from_raw(pointer, *type_id, layout.rils_type().clone())
            },
        )
    }
    pub fn sequence_borrows(&self) -> Result<Rc<super::SequenceBorrowLedger>, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        let DropKind::Sequence { backend, .. } = &layout.drop_kind else {
            return Err("value is not a sequence".into());
        };
        Ok(unsafe { backend.shared(pointer) }.borrows())
    }
    pub fn layout(&self) -> Result<Rc<DynamicLayout>, String> {
        self.root.project(&self.path).map(|(_, layout)| layout)
    }

    pub fn with_rust<T: 'static, R>(&self, callback: impl FnOnce(&T) -> R) -> Result<R, String> {
        self.root.with_path(&self.path, callback)
    }

    pub fn copy_owned(&self) -> Result<DynamicValue, String> {
        self.root.copy_path(&self.path)
    }

    pub fn project(&self, step: DynamicPathStep) -> Result<Self, String> {
        let path = self.path.appended(step);
        self.root.project(&path)?;
        Ok(Self {
            root: self.root,
            path,
        })
    }

    pub fn field(&self, index: usize) -> Result<Self, String> {
        self.project(DynamicPathStep::Field(index))
    }

    pub fn option_item(&self) -> Result<Self, String> {
        self.project(DynamicPathStep::Some)
    }

    pub fn variant_payload(&self) -> Result<Self, String> {
        self.project(DynamicPathStep::Variant(self.variant_index()?))
    }

    pub fn sequence_item(&self, index: usize) -> Result<Self, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        let DropKind::Sequence { backend, .. } = &layout.drop_kind else {
            return Err("value is not a sequence".into());
        };
        // SAFETY: the shared root borrow retains this header and all its slots
        // for 'a. Rebase the short-lived view onto the allocation owner rather
        // than resolving the outer sequence again on each leaf access. Lexical
        // references keep their original owner/path separately from these views.
        unsafe { backend.shared(pointer) }.item(index)
    }

    pub fn option_is_some(&self) -> Result<bool, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        if !matches!(layout.drop_kind, DropKind::Option { .. }) {
            return Err(format!("{} is not optional", layout.rils_type()));
        }
        // SAFETY: a constructed option always initializes its tag byte.
        Ok(unsafe { ptr::read(pointer) == 1 })
    }

    pub fn variant_index(&self) -> Result<usize, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        let DropKind::Variant(variant) = &layout.drop_kind else {
            return Err(format!("{} is not a variant", layout.rils_type()));
        };
        // SAFETY: a constructed variant initializes a u32 tag.
        let index = unsafe { ptr::read(pointer.cast::<u32>()) } as usize;
        if index >= variant.alternatives.len() {
            return Err(format!("variant index {index} is out of bounds"));
        }
        Ok(index)
    }

    pub fn with_sequence_item<R>(
        &self,
        index: usize,
        callback: impl FnOnce(DynamicValueRef<'_>) -> R,
    ) -> Result<R, String> {
        let item = self.sequence_item(index)?;
        Ok(callback(item))
    }

    /// Validate an indexed view without exposing the backing allocation.
    pub fn indexed(&self) -> Result<super::IndexedView<'_>, String> {
        super::IndexedView::new(self.clone())
    }

    pub fn sequence_len(&self) -> Result<usize, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        let DropKind::Sequence { backend, .. } = &layout.drop_kind else {
            return Err("value is not a sequence".into());
        };
        Ok(unsafe { backend.shared(pointer) }.len())
    }
}

impl DynamicValue {
    pub fn view(&self) -> DynamicValueRef<'_> {
        DynamicValueRef {
            root: self,
            path: ProjectionPath::new(),
        }
    }
    /// Resolve a complete native path without copying any of its payloads.
    pub fn view_path(&self, path: &[DynamicPathStep]) -> Result<DynamicValueRef<'_>, String> {
        self.project(path)?;
        Ok(DynamicValueRef {
            root: self,
            path: ProjectionPath::from(path),
        })
    }
    pub(super) fn project(
        &self,
        path: &[DynamicPathStep],
    ) -> Result<(*const u8, Rc<DynamicLayout>), String> {
        self.project_slot(path)
            .map(|(pointer, layout, _)| (pointer, layout))
    }

    /// Mutating an indexed child must go through its backend's mutable slot,
    /// including when the leaf is several fields below that child.
    pub(super) fn project_mut(
        &mut self,
        path: &[DynamicPathStep],
    ) -> Result<(*mut u8, Rc<DynamicLayout>), String> {
        if let Some(view) = self.indexed_child_mut(path)? {
            return view.root.project_mut(&view.path);
        }
        self.project(path)
            .map(|(pointer, layout)| (pointer.cast_mut(), layout))
    }

    fn indexed_child_mut(
        &mut self,
        path: &[DynamicPathStep],
    ) -> Result<Option<super::DynamicValueMut<'_>>, String> {
        let Some((position, DynamicPathStep::Index(index))) = path
            .iter()
            .enumerate()
            .find(|(_, step)| matches!(step, DynamicPathStep::Index(_)))
        else {
            return Ok(None);
        };
        let (pointer, layout) = self.project(&path[..position])?;
        let DropKind::Sequence { backend, .. } = &layout.drop_kind else {
            return Err("native index requires sequence storage".into());
        };
        // SAFETY: the initialized sequence has this registered header and the
        // exclusive root borrow covers the backend and its returned slot.
        let storage = unsafe { backend.mutable(pointer.cast_mut()) };
        let mut view = storage.item_mut(*index)?;
        view.path.extend_from_slice(&path[position + 1..]);
        Ok(Some(view))
    }

    pub(super) fn project_slot(
        &self,
        path: &[DynamicPathStep],
    ) -> Result<(*const u8, Rc<DynamicLayout>, &InitState), String> {
        self.ensure_initialized()?;
        let mut state = &self.state;
        let mut pointer = self.storage.pointer();
        let mut layout = self.descriptor.clone();
        for step in path {
            match (step, &layout.drop_kind) {
                (DynamicPathStep::Field(index), DropKind::Record(_) | DropKind::Array { .. }) => {
                    let (offset, child) = layout.field_slot(*index)?;
                    if !state.child(*step).is_live() {
                        return Err(format!("record field {index} has been moved"));
                    }
                    pointer = unsafe { pointer.add(offset) };
                    layout = child;
                    state = state.child(*step);
                }
                (DynamicPathStep::Some, DropKind::Option { item, item_offset }) => {
                    // SAFETY: every initialized option has a tag at byte zero.
                    if unsafe { ptr::read(pointer) } != 1 {
                        return Err("optional value is None".into());
                    }
                    // SAFETY: Layout::extend aligned the child offset.
                    pointer = unsafe { pointer.add(*item_offset) };
                    layout = item.clone();
                    state = state.child(*step);
                }
                (DynamicPathStep::Variant(index), DropKind::Variant(variant)) => {
                    let child = variant
                        .alternatives
                        .get(*index)
                        .ok_or_else(|| format!("variant index {index} is out of bounds"))?;
                    // SAFETY: every initialized variant has a u32 tag at byte zero.
                    if unsafe { ptr::read(pointer.cast::<u32>()) } as usize != *index {
                        return Err(format!("variant {index} is not active"));
                    }
                    // SAFETY: the payload offset was aligned for every variant.
                    pointer = unsafe { pointer.add(variant.payload_offset) };
                    layout = child.clone();
                    state = state.child(*step);
                }
                (DynamicPathStep::Index(index), DropKind::Sequence { backend, .. }) => {
                    // SAFETY: the descriptor binds this initialized header to
                    // its backend; the root borrow retains it for this traversal.
                    let storage = unsafe { backend.shared(pointer) };
                    let view = storage.item(*index)?;
                    let (child_pointer, child_layout, child_state) =
                        view.root.project_slot(&view.path)?;
                    pointer = child_pointer;
                    layout = child_layout;
                    state = child_state;
                }
                _ => return Err(format!("cannot apply {step:?} to {}", layout.rils_type)),
            }
        }
        if !state.is_live() {
            return Err("native projection has been moved".into());
        }
        Ok((pointer, DynamicLayout::retain_handle(layout), state))
    }

    /// Borrow a typed leaf through records, options, variants and sequences.
    /// The returned reference is confined to the callback.
    pub fn with_path<T: 'static, R>(
        &self,
        path: &[DynamicPathStep],
        f: impl FnOnce(&T) -> R,
    ) -> Result<R, String> {
        let (pointer, layout) = self.project(path)?;
        if !matches!(layout.drop_kind, DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>())
        {
            return Err(format!("native leaf is not {}", std::any::type_name::<T>()));
        }
        // SAFETY: every projection checked its tag and the leaf descriptor
        // checked the exact Rust type before the reference was constructed.
        Ok(f(unsafe { &*pointer.cast::<T>() }))
    }

    /// Mutably borrow a typed nested leaf under an exclusive root borrow.
    pub fn with_path_mut<T: 'static, R>(
        &mut self,
        path: &[DynamicPathStep],
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, String> {
        let (pointer, layout) = self.project_mut(path)?;
        if !matches!(layout.drop_kind, DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>())
        {
            return Err(format!("native leaf is not {}", std::any::type_name::<T>()));
        }
        // SAFETY: every projection checked its tag and &mut self protects the
        // whole nested value for the duration of this callback.
        Ok(f(unsafe { &mut *pointer.cast::<T>() }))
    }

    /// Copy a live nested value when its complete concrete layout is Copy.
    /// This also works for composed records and optional values, without
    /// decoding them into an interpreter-level representation.
    pub fn copy_path(&self, path: &[DynamicPathStep]) -> Result<Self, String> {
        let (pointer, layout, state) = self.project_slot(path)?;
        // SAFETY: project checked the state and exact layout, and &self keeps
        // the source alive while each registered handle retains its owner.
        unsafe { Self::copy_at(layout, pointer, state) }
    }

    fn field_parent(
        &self,
        path: &[DynamicPathStep],
    ) -> Result<(*const u8, usize, usize, Rc<DynamicLayout>), String> {
        let (&last, parents) = path
            .split_last()
            .ok_or_else(|| "native path is empty".to_owned())?;
        let DynamicPathStep::Field(index) = last else {
            return Err("a movable nested field path must end in Field".into());
        };
        let (pointer, layout) = self.project(parents)?;
        let (offset, child) = layout.field_slot(index)?;
        Ok((pointer, index, offset, child))
    }

    /// Resolve a record field's concrete layout, including when that field
    /// has already been moved out and is waiting for an assignment.
    pub fn path_field_layout(&self, path: &[DynamicPathStep]) -> Result<Rc<DynamicLayout>, String> {
        self.field_parent(path).map(|(_, _, _, layout)| layout)
    }

    /// Inspect ownership without reading a moved field's payload.
    pub fn path_field_is_live(&self, path: &[DynamicPathStep]) -> Result<bool, String> {
        self.field_parent(path)?;
        let (&step, parents) = path.split_last().expect("validated field path");
        let (_, _, state) = self.project_slot(parents)?;
        Ok(state.child(step).is_live())
    }

    pub fn take_path_field(&mut self, path: &[DynamicPathStep]) -> Result<Self, String> {
        self.check_path_move(path)?;
        let (pointer, layout) = self.project(path)?;
        if layout.has_sequence_children() && self.view_path(path)?.has_storage_references()? {
            return Err("cannot move referenced native storage".into());
        }
        self.field_parent(path)?;
        let mut value = Self::uninitialized(layout.clone());
        let state = self.replace_state(path, InitState::Empty)?;
        // SAFETY: both ranges have the same layout; the state transfer revokes
        // source ownership before any destructor can observe either range.
        unsafe {
            ptr::copy_nonoverlapping(pointer, value.storage.pointer_mut(), layout.layout.size())
        };
        value.state = state;
        Ok(value)
    }

    pub fn put_path_field(&mut self, path: &[DynamicPathStep], value: Self) -> Result<(), String> {
        if self.path_field_is_live(path)? {
            return Err(format!(
                "record field at path {path:?} is already initialized"
            ));
        }
        self.replace_path_field(path, value)?;
        Ok(())
    }

    pub fn replace_path_field(
        &mut self,
        path: &[DynamicPathStep],
        value: Self,
    ) -> Result<Option<Self>, String> {
        self.check_path_write(path, false)?;
        self.field_parent(path)?;
        self.replace_at(path, value)
    }

    pub fn replace_path_owned(
        &mut self,
        path: &[DynamicPathStep],
        value: Self,
    ) -> Result<Option<Self>, String> {
        self.check_path_write(path, false)?;
        self.replace_path_reference(path, value)
    }

    /// Equal mutable references can coexist. Replacing an ancestor of a live
    /// descendant reference remains forbidden; the place keeps its ledger.
    pub fn replace_path_reference(
        &mut self,
        path: &[DynamicPathStep],
        value: Self,
    ) -> Result<Option<Self>, String> {
        value.ensure_initialized()?;
        if value.has_active_references()? {
            return Err("cannot transfer a referenced native replacement".into());
        }
        self.check_path_write(path, true)?;
        if path.is_empty() {
            if !self.descriptor.compatible_with(&value.descriptor) {
                return Err("native replacement has a different layout".into());
            }
            let ledger = self.path_borrows.take();
            let previous = std::mem::replace(self, value);
            self.path_borrows = ledger.map(std::cell::OnceCell::from).unwrap_or_default();
            return Ok(Some(previous));
        }
        if let Some((DynamicPathStep::Index(index), parents)) = path.split_last() {
            self.view_path(parents)?
                .sequence_borrows()?
                .check_element_write(*index)?;
        }
        self.replace_at(path, value)
    }

    fn replace_at(
        &mut self,
        path: &[DynamicPathStep],
        mut value: Self,
    ) -> Result<Option<Self>, String> {
        value.ensure_initialized()?;
        if value.has_active_references()? {
            return Err("cannot transfer a referenced native replacement".into());
        }
        let (pointer, layout, live) = if matches!(path.last(), Some(DynamicPathStep::Field(_))) {
            let (parent, _, offset, layout) = self.field_parent(path)?;
            (
                unsafe { parent.add(offset) },
                layout,
                self.path_field_is_live(path)?,
            )
        } else {
            let (pointer, layout) = self.project(path)?;
            (pointer, layout, true)
        };
        if !layout.compatible_with(&value.descriptor) {
            return Err("native replacement has a different layout".into());
        }
        let mut previous = live.then(|| Self::uninitialized(layout.clone()));
        // Resolve mutable backend projections before transferring any bytes.
        // An access error leaves the input and destination ownership unchanged.
        let old = self.replace_state(path, value.state.clone())?;
        // SAFETY: all validation is complete, and &mut self covers both moves.
        // No callbacks or fallible operations occur between the byte transfers.
        unsafe {
            if let Some(previous) = &mut previous {
                ptr::copy_nonoverlapping(
                    pointer,
                    previous.storage.pointer_mut(),
                    layout.layout.size(),
                );
            }
            ptr::copy_nonoverlapping(
                value.storage.pointer(),
                pointer.cast_mut(),
                layout.layout.size(),
            );
        }
        value.state = InitState::Empty;
        if let Some(previous) = &mut previous {
            previous.state = old;
        }
        Ok(previous)
    }

    pub(super) fn replace_state(
        &mut self,
        path: &[DynamicPathStep],
        value: InitState,
    ) -> Result<InitState, String> {
        if let Some(view) = self.indexed_child_mut(path)? {
            return view.root.replace_state(&view.path, value);
        }
        Ok(self.state.replace(path, value))
    }
}
