//! Standard-library policy for a contiguous sequence of runtime-layout elements.
use std::{cell::OnceCell, rc::Rc};

use rils_value::{
    DynamicLayout, DynamicPathStep, DynamicValue, DynamicValueMut, DynamicValueRef, OwnedElements,
    SequenceBackend, SequenceBorrowLedger, ValueBuffer,
};

use super::hashed::KeyIndex;

/// Mutation capabilities used by standard-library method bodies. They are not
/// runtime method-name registrations and may be implemented by another backend.
pub trait SequenceStorage: SequenceBackend {
    fn insert(&mut self, index: usize, value: DynamicValue) -> Result<(), String>;
    fn remove(&mut self, index: usize) -> Result<DynamicValue, String>;
    fn swap_remove(&mut self, index: usize) -> Result<DynamicValue, String>;
    fn truncate(&mut self, length: usize) -> Result<(), String>;
    fn swap(&mut self, left: usize, right: usize) -> Result<(), String>;
    fn reserve(&mut self, additional: usize) -> Result<(), String>;
}

pub struct Contiguous {
    layout: Rc<DynamicLayout>,
    buffer: Option<Box<Allocation>>,
    length: usize,
    borrows: Rc<SequenceBorrowLedger>,
}

struct Allocation {
    slots: ValueBuffer,
    // Only key operations install an index. The inline sequence header stays
    // the same size, including for existing host-built collections.
    key_index: OnceCell<Rc<KeyIndex>>,
}

impl Contiguous {
    pub(super) fn key_index(&self) -> Option<&Rc<KeyIndex>> {
        self.buffer.as_ref()?.key_index.get()
    }

    pub(super) fn publish_index(&self, index: KeyIndex) -> Rc<KeyIndex> {
        self.buffer
            .as_ref()
            .expect("indexing a nonempty sequence")
            .key_index
            .get_or_init(|| Rc::new(index))
            .clone()
    }

    pub(super) fn push_hashed(&mut self, hash: u64, entry: DynamicValue) -> Result<(), String> {
        let slot = self.length;
        let buffer = self.insert_slot(slot, entry)?;
        if slot == 0 {
            buffer.key_index.get_or_init(Rc::default);
        }
        if let Some(index) = buffer.key_index.get_mut() {
            Rc::make_mut(index).push(hash);
        }
        Ok(())
    }

    /// The schema supplies the value path; replacing it retains the original key and bucket.
    pub(super) fn replace_entry_value(
        &mut self,
        slot: usize,
        value_path: Vec<DynamicPathStep>,
        value: DynamicValue,
    ) -> Result<DynamicValue, String> {
        self.borrows.check_structural_mutation()?;
        let allocation = self.slot_allocation_mut(slot)?;
        let mut field = allocation.slots.view_mut(slot)?;
        for step in value_path {
            field = field.into_project(step)?;
        }
        field.replace_value(value)
    }

    fn slot_allocation_mut(&mut self, index: usize) -> Result<&mut Allocation, String> {
        if index >= self.length {
            return Err(format!("sequence index {index} is out of bounds"));
        }
        Ok(self.buffer.as_deref_mut().expect("nonempty sequence"))
    }

    fn item_layout(&self) -> Result<Rc<DynamicLayout>, String> {
        // Once allocated, the buffer retains the concrete descriptor. Reusing
        // it avoids recreating an external handle for the deferred layout on
        // each insertion while keeping empty recursive headers lazy.
        match &self.buffer {
            Some(buffer) => Ok(buffer.slots.item_layout().clone()),
            None => self.layout.sequence_item(),
        }
    }

    fn available(&self) -> Result<(), String> {
        self.borrows.check_structural_mutation()?;
        if self
            .buffer
            .as_deref()
            .map(|buffer| buffer.slots.has_active_references())
            .transpose()?
            .unwrap_or(false)
        {
            return Err("cannot structurally mutate referenced buffer slots".into());
        }
        Ok(())
    }

    fn buffer_capacity(&self) -> usize {
        self.buffer
            .as_ref()
            .map_or(0, |buffer| buffer.slots.capacity())
    }

    fn reserve_for(&mut self, required: usize) -> Result<(), String> {
        let capacity = self.buffer_capacity();
        if capacity >= required {
            return Ok(());
        }
        let next = capacity
            .checked_mul(2)
            .unwrap_or(required)
            .max(required)
            .max(4);
        if let Some(buffer) = &mut self.buffer {
            buffer.slots.resize_allocation(next)?;
        } else {
            self.buffer = Some(Box::new(Allocation {
                slots: ValueBuffer::new(self.layout.sequence_item()?, next)?,
                key_index: OnceCell::new(),
            }));
        }
        Ok(())
    }

    pub fn reserve_exact_initial(&mut self, capacity: usize) -> Result<(), String> {
        if capacity == 0 || self.item_layout()?.layout().size() == 0 {
            return Ok(());
        }
        if self.buffer.is_some() {
            return self.reserve_for(capacity);
        }
        self.buffer = Some(Box::new(Allocation {
            slots: ValueBuffer::new(self.layout.sequence_item()?, capacity)?,
            key_index: OnceCell::new(),
        }));
        Ok(())
    }

    pub fn capacity(&self) -> usize {
        if self
            .item_layout()
            .is_ok_and(|item| item.layout().size() == 0)
        {
            return usize::MAX;
        }
        self.buffer_capacity()
    }
    pub fn allocated_bytes(&self) -> usize {
        self.buffer
            .as_deref()
            .map_or(0, |buffer| buffer.slots.allocated_bytes())
    }
}

// SAFETY: both accessors project the same checked array slot; mutations require
// exclusive access and validate the shared ledger before relocating any slots.
unsafe impl SequenceBackend for Contiguous {
    fn build(
        layout: &DynamicLayout,
        elements: &mut dyn Iterator<Item = Result<DynamicValue, String>>,
    ) -> Result<Self, String> {
        let mut result = Self {
            layout: layout.retained(),
            buffer: None,
            length: 0,
            borrows: Rc::new(SequenceBorrowLedger::new(0)),
        };
        for element in elements {
            result.insert(result.length, element?)?;
        }
        Ok(result)
    }
    fn len(&self) -> usize {
        self.length
    }
    fn item(&self, index: usize) -> Result<DynamicValueRef<'_>, String> {
        if index >= self.length {
            return Err(format!("sequence index {index} is out of bounds"));
        }
        self.buffer
            .as_deref()
            .expect("nonempty sequence")
            .slots
            .view(index)
    }
    fn item_mut(&mut self, index: usize) -> Result<DynamicValueMut<'_>, String> {
        self.borrows.check_element_write(index)?;
        let buffer = self.slot_allocation_mut(index)?;
        let view = buffer.slots.view_mut(index)?;
        buffer.key_index.take();
        Ok(view)
    }
    fn borrows(&self) -> Rc<SequenceBorrowLedger> {
        self.borrows.clone()
    }
    fn drain(&mut self) -> Result<OwnedElements, String> {
        self.available()?;
        if let Some(buffer) = &self.buffer {
            buffer.slots.check_complete_prefix(self.length)?;
        }
        let item = self.item_layout()?;
        let length = std::mem::take(&mut self.length);
        self.borrows.set_length(0)?;
        match self.buffer.take() {
            Some(buffer) => buffer.slots.into_elements(length),
            None => OwnedElements::from_values(item, []),
        }
    }
}

impl Contiguous {
    fn insert_slot(
        &mut self,
        index: usize,
        value: DynamicValue,
    ) -> Result<&mut Allocation, String> {
        self.available()?;
        value.view_path(&[])?;
        if index > self.length {
            return Err(format!("sequence index {index} is out of bounds"));
        }
        if !self.item_layout()?.compatible_with(value.descriptor()) {
            return Err("sequence item has a different layout".into());
        }
        if value.has_active_references()? {
            return Err("cannot transfer a referenced sequence item".into());
        }
        let length = self
            .length
            .checked_add(1)
            .ok_or("sequence length exceeds the address space")?;
        self.reserve_for(length)?;
        let buffer = self.buffer.as_mut().expect("reserved allocation");
        buffer.slots.move_within(index..self.length, index + 1)?;
        buffer.slots.write(index, value)?;
        self.length = length;
        self.borrows.set_length(length)?;
        Ok(buffer)
    }
}

impl SequenceStorage for Contiguous {
    fn insert(&mut self, index: usize, value: DynamicValue) -> Result<(), String> {
        self.insert_slot(index, value)?.key_index.take();
        Ok(())
    }
    fn remove(&mut self, index: usize) -> Result<DynamicValue, String> {
        self.available()?;
        if index >= self.length {
            return Err(format!("sequence index {index} is out of bounds"));
        }
        let buffer = self.buffer.as_mut().expect("nonempty sequence");
        let value = buffer.slots.take(index)?;
        buffer.key_index.take();
        buffer.slots.move_within(index + 1..self.length, index)?;
        self.length -= 1;
        self.borrows.set_length(self.length)?;
        Ok(value)
    }
    fn swap_remove(&mut self, index: usize) -> Result<DynamicValue, String> {
        self.available()?;
        if index >= self.length {
            return Err(format!("sequence index {index} is out of bounds"));
        }
        let buffer = self.buffer.as_mut().expect("nonempty sequence");
        let value = buffer.slots.take(index)?;
        let last = self.length - 1;
        if index != last {
            buffer.slots.move_within(last..self.length, index)?;
        }
        if let Some(cache) = buffer.key_index.get_mut() {
            Rc::make_mut(cache).swap_remove(index);
        }
        self.length = last;
        self.borrows.set_length(last)?;
        Ok(value)
    }
    fn truncate(&mut self, length: usize) -> Result<(), String> {
        self.available()?;
        while self.length > length {
            self.length -= 1;
            self.borrows.set_length(self.length)?;
            let buffer = self.buffer.as_mut().expect("nonempty sequence");
            buffer.key_index.take();
            buffer.slots.drop_slot(self.length)?;
        }
        Ok(())
    }
    fn swap(&mut self, left: usize, right: usize) -> Result<(), String> {
        self.available()?;
        if left >= self.length || right >= self.length {
            return Err("sequence swap index is out of bounds".into());
        }
        let buffer = self.buffer.as_mut().expect("nonempty sequence");
        buffer.slots.swap(left, right)?;
        buffer.key_index.take();
        Ok(())
    }
    fn reserve(&mut self, additional: usize) -> Result<(), String> {
        self.available()?;
        let required = self
            .length
            .checked_add(additional)
            .ok_or_else(|| "capacity overflow".to_owned())?;
        if self.item_layout()?.layout().size() == 0 {
            return Ok(());
        }
        self.reserve_for(required)
    }
}
