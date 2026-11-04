//! Checked access to leaves inside heterogeneous native compositions.

use std::{any::TypeId, ptr, rc::Rc};

use super::{DropKind, DynamicLayout, DynamicValue, sequence::SequenceStorage};

/// One checked projection into a runtime-composed native value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    pub(super) path: Vec<DynamicPathStep>,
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
        if !matches!(layout.drop_kind, DropKind::Sequence { .. }) {
            return Err(format!("{} is not a sequence", layout.rils_type()));
        }
        // SAFETY: project checked every parent and this exact sequence layout.
        Ok(unsafe { &*pointer.cast::<SequenceStorage>() }
            .borrows
            .clone())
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
        let mut path = self.path.clone();
        path.push(step);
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
        self.project(DynamicPathStep::Index(index))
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
        item.layout()?;
        Ok(callback(item))
    }

    /// Validate an indexed view without exposing the backing allocation.
    pub fn indexed(&self) -> Result<super::IndexedView<'_>, String> {
        super::IndexedView::new(self.clone())
    }

    pub fn sequence_len(&self) -> Result<usize, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        if !matches!(layout.drop_kind, DropKind::Sequence { .. }) {
            return Err(format!("{} is not a sequence", layout.rils_type()));
        }
        // SAFETY: a constructed sequence initializes exactly one SequenceStorage.
        Ok(unsafe { &*pointer.cast::<SequenceStorage>() }.items.len())
    }
}

impl DynamicValue {
    pub fn view(&self) -> DynamicValueRef<'_> {
        DynamicValueRef {
            root: self,
            path: Vec::new(),
        }
    }
    /// Resolve a complete native path without copying any of its payloads.
    pub fn view_path(&self, path: &[DynamicPathStep]) -> Result<DynamicValueRef<'_>, String> {
        self.project(path)?;
        Ok(DynamicValueRef {
            root: self,
            path: path.to_vec(),
        })
    }
    pub(super) fn project(
        &self,
        path: &[DynamicPathStep],
    ) -> Result<(*const u8, Rc<DynamicLayout>), String> {
        self.ensure_initialized()?;
        let mut pointer = self.storage.pointer();
        let mut layout = self.descriptor.clone();
        for step in path {
            match (step, &layout.drop_kind) {
                (DynamicPathStep::Field(index), DropKind::Record(record)) => {
                    let field = record.field(*index)?;
                    // SAFETY: the field index is in the initialized tag prefix.
                    if unsafe { ptr::read(pointer.add(*index)) } != 1 {
                        return Err(format!("record field `{}` has been moved", field.name()));
                    }
                    // SAFETY: the checked field offset is aligned for its child.
                    pointer = unsafe { pointer.add(field.offset()) };
                    layout = field.layout_handle();
                }
                (DynamicPathStep::Some, DropKind::Option { item, item_offset }) => {
                    // SAFETY: every initialized option has a tag at byte zero.
                    if unsafe { ptr::read(pointer) } != 1 {
                        return Err("optional value is None".into());
                    }
                    // SAFETY: Layout::extend aligned the child offset.
                    pointer = unsafe { pointer.add(*item_offset) };
                    layout = item.clone();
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
                }
                (DynamicPathStep::Index(index), DropKind::Sequence { item }) => {
                    // SAFETY: this descriptor initializes a SequenceStorage
                    // and the owner is borrowed for the entire callback.
                    let storage = unsafe { &*pointer.cast::<SequenceStorage>() };
                    let child = storage
                        .items
                        .get(*index)
                        .ok_or_else(|| format!("sequence index {index} is out of bounds"))?;
                    debug_assert_eq!(item.rils_type(), child.descriptor.rils_type());
                    pointer = child.storage.pointer();
                    layout = child.descriptor.retained();
                }
                _ => return Err(format!("cannot apply {step:?} to {}", layout.rils_type)),
            }
        }
        Ok((pointer, DynamicLayout::retain_handle(layout)))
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
        let (pointer, layout) = self.project(path)?;
        if !matches!(layout.drop_kind, DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>())
        {
            return Err(format!("native leaf is not {}", std::any::type_name::<T>()));
        }
        // SAFETY: every projection checked its tag and &mut self protects the
        // whole nested value for the duration of this callback.
        Ok(f(unsafe { &mut *pointer.cast_mut().cast::<T>() }))
    }

    /// Copy a live nested value when its complete concrete layout is Copy.
    /// This also works for composed records and optional values, without
    /// decoding them into an interpreter-level representation.
    pub fn copy_path(&self, path: &[DynamicPathStep]) -> Result<Self, String> {
        let (pointer, layout) = self.project(path)?;
        // SAFETY: project checked the tags and exact layout, and &self keeps
        // the source alive while each registered handle retains its owner.
        unsafe { Self::copy_at(layout, pointer) }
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
        let DropKind::Record(record) = &layout.drop_kind else {
            return Err(format!("{} is not a record or aggregate", layout.rils_type));
        };
        let field = record.field(index)?;
        Ok((pointer, index, field.offset(), field.layout_handle()))
    }

    /// Resolve a record field's concrete layout, including when that field
    /// has already been moved out and is waiting for an assignment.
    pub fn path_field_layout(&self, path: &[DynamicPathStep]) -> Result<Rc<DynamicLayout>, String> {
        self.field_parent(path).map(|(_, _, _, layout)| layout)
    }

    /// Inspect the final field's initialization tag without reading its payload.
    /// All parent steps and the final field index must still be valid.
    pub fn path_field_is_live(&self, path: &[DynamicPathStep]) -> Result<bool, String> {
        let (parent, index, _, _) = self.field_parent(path)?;
        // SAFETY: field_parent resolved initialized parents and checked index
        // against the final record's field-tag prefix.
        Ok(unsafe { ptr::read(parent.add(index)) == 1 })
    }

    /// Move a record field through any live option, variant or sequence parent.
    /// Only the final field becomes empty; all ancestors stay initialized.
    pub fn take_path_field(&mut self, path: &[DynamicPathStep]) -> Result<Self, String> {
        self.check_path_move(path)?;
        let (parent, index, offset, layout) = self.field_parent(path)?;
        // SAFETY: field_parent checked the index against an initialized record.
        if unsafe { ptr::read(parent.add(index)) } != 1 {
            return Err(format!("record field at path {path:?} has been moved"));
        }
        let mut child = Self::uninitialized(layout.clone());
        // SAFETY: the live field has the exact child layout and aligned offset.
        unsafe {
            ptr::copy_nonoverlapping(
                parent.add(offset),
                child.storage.pointer_mut(),
                layout.layout.size(),
            );
            ptr::write(parent.cast_mut().add(index), 0);
        }
        child.initialized = true;
        Ok(child)
    }

    /// Restore an empty record field through a checked composite parent path.
    pub fn put_path_field(
        &mut self,
        path: &[DynamicPathStep],
        mut value: Self,
    ) -> Result<(), String> {
        value.ensure_initialized()?;
        let (parent, index, offset, layout) = self.field_parent(path)?;
        if !layout.compatible_with(&value.descriptor) {
            return Err(format!(
                "record field at path {path:?} has a different layout"
            ));
        }
        // SAFETY: field_parent checked the index against an initialized record.
        if unsafe { ptr::read(parent.add(index)) } == 1 {
            return Err(format!(
                "record field at path {path:?} is already initialized"
            ));
        }
        // SAFETY: the source has the exact child layout. Clearing its live bit
        // transfers its destructor to this field's live tag.
        unsafe {
            ptr::copy_nonoverlapping(
                value.storage.pointer(),
                parent.cast_mut().add(offset),
                value.storage.size(),
            );
            value.initialized = false;
            ptr::write(parent.cast_mut().add(index), 1);
        }
        Ok(())
    }

    /// Assign a record field through a checked composite path. The previous
    /// value, if present, remains owned by the caller and is dropped exactly
    /// once. A layout mismatch leaves the record untouched.
    pub fn replace_path_field(
        &mut self,
        path: &[DynamicPathStep],
        value: Self,
    ) -> Result<Option<Self>, String> {
        self.check_path_write(path, false)?;
        self.replace_path_field_unchecked_borrows(path, value)
    }

    /// Assign an owned place while rejecting references to that place or its descendants.
    pub fn replace_path_owned(
        &mut self,
        path: &[DynamicPathStep],
        value: Self,
    ) -> Result<Option<Self>, String> {
        self.check_path_write(path, false)?;
        self.replace_path_reference(path, value)
    }

    /// Replace a root, field, active sum payload, or sequence item through a
    /// lexical reference. Equal mutable references may coexist; live descendant
    /// references prevent replacing their parent. The old value is returned
    /// with sole ownership, while the place retains its original borrow ledger.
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
        match path.split_last() {
            None => {
                if !self.descriptor.compatible_with(&value.descriptor) {
                    return Err("native replacement has a different layout".into());
                }
                let ledger = self.path_borrows.take();
                let previous = std::mem::replace(self, value);
                self.path_borrows = ledger.map(std::cell::OnceCell::from).unwrap_or_default();
                Ok(Some(previous))
            }
            Some((DynamicPathStep::Field(_), _)) => {
                self.replace_path_field_unchecked_borrows(path, value)
            }
            Some((DynamicPathStep::Index(index), parents)) => {
                let (pointer, layout) = self.project(parents)?;
                let DropKind::Sequence { item } = &layout.drop_kind else {
                    return Err("native indexed reference requires a sequence".into());
                };
                if !item.resolve()?.compatible_with(&value.descriptor) {
                    return Err("native sequence item has a different layout".into());
                }
                // SAFETY: project checked the sequence and &mut self provides
                // exclusive access for the entire replacement operation.
                let storage = unsafe { &mut *pointer.cast_mut().cast::<SequenceStorage>() };
                storage.borrows.check_element_write(*index)?;
                let slot = storage
                    .items
                    .get_mut(*index)
                    .ok_or("native index is out of bounds")?;
                slot.replace_path_reference(&[], value)
            }
            Some((DynamicPathStep::Some | DynamicPathStep::Variant(_), _)) => {
                let (pointer, layout) = self.project(path)?;
                if !layout.compatible_with(&value.descriptor) {
                    return Err("native sum payload has a different layout".into());
                }
                let mut previous = Self::uninitialized(layout.clone());
                let mut value = value;
                // SAFETY: project verified the active tag and aligned payload.
                // Compatible layouts and &mut self allow ownership transfer into
                // a fresh old-value buffer before installing the new payload.
                // The parent tag stays active; no callback can observe the move.
                unsafe {
                    ptr::copy_nonoverlapping(
                        pointer,
                        previous.storage.pointer_mut(),
                        layout.layout().size(),
                    );
                    ptr::copy_nonoverlapping(
                        value.storage.pointer(),
                        pointer.cast_mut(),
                        layout.layout().size(),
                    );
                }
                previous.initialized = true;
                value.initialized = false;
                Ok(Some(previous))
            }
        }
    }

    pub(super) fn replace_path_field_unchecked_borrows(
        &mut self,
        path: &[DynamicPathStep],
        mut value: Self,
    ) -> Result<Option<Self>, String> {
        value.ensure_initialized()?;
        let (parent, index, offset, layout) = self.field_parent(path)?;
        if !layout.compatible_with(&value.descriptor) {
            return Err(format!(
                "record field at path {path:?} has a different layout"
            ));
        }
        // SAFETY: field_parent checked the record and index. Its tag owns the
        // old value if live; copying to a fresh owner and clearing the tag
        // transfers that ownership before installing the new value.
        let previous = if unsafe { ptr::read(parent.add(index)) } == 1 {
            let mut old = Self::uninitialized(layout.clone());
            unsafe {
                ptr::copy_nonoverlapping(
                    parent.add(offset),
                    old.storage.pointer_mut(),
                    layout.layout().size(),
                );
                ptr::write(parent.cast_mut().add(index), 0);
            }
            old.initialized = true;
            Some(old)
        } else {
            None
        };
        // SAFETY: the child descriptor was checked above, and the field is
        // now empty. Clearing the source's live bit transfers its destructor.
        unsafe {
            ptr::copy_nonoverlapping(
                value.storage.pointer(),
                parent.cast_mut().add(offset),
                value.storage.size(),
            );
            value.initialized = false;
            ptr::write(parent.cast_mut().add(index), 1);
        }
        Ok(previous)
    }
}
