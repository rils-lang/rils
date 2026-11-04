//! Homogeneous allocation and slot transfers, independent of collection policy.
use std::{cell::OnceCell, ops::Range, ptr, rc::Rc};

use super::{
    DynamicLayout, DynamicPathStep, DynamicValue, DynamicValueMut, DynamicValueRef, InitState,
    OwnedElements,
};
use crate::storage::RawStorage;

/// Owns an aligned allocation and the sparse initialization state of its slots.
/// The caller chooses capacity and ordering; this type has no growth policy.
pub struct ValueBuffer {
    value: DynamicValue,
    item: Rc<DynamicLayout>,
    capacity: usize,
}

impl ValueBuffer {
    pub fn new(item: Rc<DynamicLayout>, capacity: usize) -> Result<Self, String> {
        let descriptor = DynamicLayout::array(item, capacity)?;
        let item = descriptor.array_item().expect("array element");
        let value = DynamicValue {
            storage: RawStorage::new(descriptor.layout(), false),
            descriptor,
            state: InitState::prefix(0),
            path_borrows: OnceCell::new(),
        };
        Ok(Self {
            value,
            item,
            capacity,
        })
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }
    pub fn allocated_bytes(&self) -> usize {
        self.value.storage.size()
    }
    pub fn item_layout(&self) -> &Rc<DynamicLayout> {
        &self.item
    }

    pub fn view(&self, index: usize) -> Result<DynamicValueRef<'_>, String> {
        self.value.view_path(&[DynamicPathStep::Field(index)])
    }

    pub fn view_mut(&mut self, index: usize) -> Result<DynamicValueMut<'_>, String> {
        self.value.view_path_mut(&[DynamicPathStep::Field(index)])
    }

    pub fn is_live(&self, index: usize) -> Result<bool, String> {
        if index >= self.capacity {
            return Err(format!("buffer index {index} is out of bounds"));
        }
        Ok(self
            .value
            .state
            .child(DynamicPathStep::Field(index))
            .is_live())
    }

    pub fn has_active_references(&self) -> Result<bool, String> {
        self.value.has_active_references()
    }

    pub fn resize_allocation(&mut self, capacity: usize) -> Result<(), String> {
        if self.value.has_active_references()? {
            return Err("cannot relocate referenced buffer slots".into());
        }
        if capacity < self.capacity {
            for index in capacity..self.capacity {
                if self.is_live(index)? {
                    return Err("cannot discard initialized buffer slots".into());
                }
            }
        }
        let descriptor = DynamicLayout::array(self.item.clone(), capacity)?;
        let mut storage = RawStorage::new(descriptor.layout(), false);
        // SAFETY: allocations have identical element layouts. Raw byte copies
        // preserve padding and inactive bytes without interpreting them as values.
        let bytes = storage.size().min(self.value.storage.size());
        unsafe {
            ptr::copy_nonoverlapping(self.value.storage.pointer(), storage.pointer_mut(), bytes)
        };
        self.value.storage = storage;
        self.item = descriptor.array_item().expect("array element");
        self.value.descriptor = descriptor;
        self.capacity = capacity;
        Ok(())
    }

    pub fn write(&mut self, index: usize, value: DynamicValue) -> Result<(), String> {
        self.value.put_field(index, value)
    }

    pub fn take(&mut self, index: usize) -> Result<DynamicValue, String> {
        self.value.take_field(index)
    }

    /// Relocate live slots into an empty or overlapping destination. The source
    /// loses ownership, and partial-move exceptions follow their corresponding bytes.
    pub fn move_within(&mut self, source: Range<usize>, destination: usize) -> Result<(), String> {
        if source.start > source.end || source.end > self.capacity {
            return Err("buffer source range is out of bounds".into());
        }
        let end = destination
            .checked_add(source.len())
            .filter(|end| *end <= self.capacity)
            .ok_or("buffer destination range is out of bounds")?;
        if source.is_empty() || source.start == destination {
            return Ok(());
        }
        if self.value.has_active_references()? {
            return Err("cannot relocate referenced buffer slots".into());
        }
        if !self.value.state.has_live_fields(source.clone()) {
            for index in source.clone() {
                if !self.is_live(index)? {
                    return Err("cannot relocate an empty buffer slot".into());
                }
            }
        }
        // The overlap already belongs to the source. Check only newly occupied
        // slots, avoiding a second scan over the entire region being shifted.
        let before = destination..end.min(source.start);
        let after = destination.max(source.end)..end;
        for index in before.chain(after) {
            if self.is_live(index)? {
                return Err("cannot overwrite a live buffer slot".into());
            }
        }
        let state = self.value.state.relocated(source.clone(), destination);
        let stride = self.item.layout().pad_to_align().size();
        // SAFETY: checked, aligned slot ranges belong to one allocation. copy
        // supports overlap; only the destination retains ownership afterwards.
        unsafe {
            let pointer = self.value.storage.pointer_mut();
            ptr::copy(
                pointer.add(source.start * stride),
                pointer.add(destination * stride),
                source.len() * stride,
            );
        }
        self.value.state = state;
        Ok(())
    }

    pub fn swap(&mut self, left: usize, right: usize) -> Result<(), String> {
        if !self.is_live(left)? || !self.is_live(right)? {
            return Err("cannot swap empty buffer slots".into());
        }
        if left == right {
            return Ok(());
        }
        if self.value.has_active_references()? {
            return Err("cannot relocate referenced buffer slots".into());
        }
        let stride = self.item.layout().pad_to_align().size();
        let a = DynamicPathStep::Field(left);
        let b = DynamicPathStep::Field(right);
        let left_state = self.value.state.child(a).clone();
        let right_state = self.value.state.child(b).clone();
        unsafe {
            let pointer = self.value.storage.pointer_mut();
            ptr::swap_nonoverlapping(
                pointer.add(left * stride),
                pointer.add(right * stride),
                stride,
            );
        }
        self.value.state.replace(&[a], right_state);
        self.value.state.replace(&[b], left_state);
        Ok(())
    }

    pub fn drop_slot(&mut self, index: usize) -> Result<(), String> {
        self.value
            .check_path_move(&[DynamicPathStep::Field(index)])?;
        if self.is_live(index)? && self.view(index)?.has_storage_references()? {
            return Err("cannot drop referenced buffer storage".into());
        }
        let (offset, layout) = self.value.descriptor.field_slot(index)?;
        let state = self.value.state.take_child(DynamicPathStep::Field(index));
        // Revoke ownership before invoking a potentially unwinding Rust destructor.
        unsafe { layout.drop_value(self.value.storage.pointer_mut().add(offset), state) };
        Ok(())
    }

    pub fn into_elements(self, length: usize) -> Result<OwnedElements, String> {
        OwnedElements::from_buffer(self.value, self.item, length)
    }

    /// Validate a prospective owning cursor without consuming this allocation.
    pub fn check_complete_prefix(&self, length: usize) -> Result<(), String> {
        self.value.check_complete_array_prefix(length)
    }
}
