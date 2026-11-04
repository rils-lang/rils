//! Standard-library policy for a contiguous sequence of runtime-layout elements.
use std::rc::Rc;

use rils_value::{
    DynamicLayout, DynamicValue, DynamicValueMut, DynamicValueRef, OwnedElements, SequenceBackend,
    SequenceBorrowLedger, ValueBuffer,
};

/// Mutation capabilities used by standard-library method bodies. They are not
/// runtime method-name registrations and may be implemented by another backend.
pub trait SequenceStorage: SequenceBackend {
    fn insert(&mut self, index: usize, value: DynamicValue) -> Result<(), String>;
    fn remove(&mut self, index: usize) -> Result<DynamicValue, String>;
    fn swap_remove(&mut self, index: usize) -> Result<DynamicValue, String>;
    fn truncate(&mut self, length: usize) -> Result<(), String>;
    fn swap(&mut self, left: usize, right: usize) -> Result<(), String>;
}

pub struct Contiguous {
    layout: Rc<DynamicLayout>,
    buffer: Option<Box<ValueBuffer>>,
    length: usize,
    borrows: Rc<SequenceBorrowLedger>,
}

impl Contiguous {
    fn item_layout(&self) -> Result<Rc<DynamicLayout>, String> {
        // Once allocated, the buffer retains the concrete descriptor. Reusing
        // it avoids recreating an external handle for the deferred layout on
        // each insertion while keeping empty recursive headers lazy.
        match &self.buffer {
            Some(buffer) => Ok(buffer.item_layout().clone()),
            None => self.layout.sequence_item(),
        }
    }

    fn available(&self) -> Result<(), String> {
        self.borrows.check_structural_mutation()?;
        if self
            .buffer
            .as_deref()
            .map(ValueBuffer::has_active_references)
            .transpose()?
            .unwrap_or(false)
        {
            return Err("cannot structurally mutate referenced buffer slots".into());
        }
        Ok(())
    }

    fn reserve_for(&mut self, required: usize) -> Result<(), String> {
        let capacity = self.buffer.as_deref().map_or(0, ValueBuffer::capacity);
        if capacity >= required {
            return Ok(());
        }
        let next = capacity
            .checked_mul(2)
            .unwrap_or(required)
            .max(required)
            .max(4);
        if let Some(buffer) = &mut self.buffer {
            buffer.resize_allocation(next)?;
        } else {
            self.buffer = Some(Box::new(ValueBuffer::new(
                self.layout.sequence_item()?,
                next,
            )?));
        }
        Ok(())
    }

    pub fn capacity(&self) -> usize {
        self.buffer.as_deref().map_or(0, ValueBuffer::capacity)
    }
    pub fn allocated_bytes(&self) -> usize {
        self.buffer
            .as_deref()
            .map_or(0, ValueBuffer::allocated_bytes)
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
            .view(index)
    }
    fn item_mut(&mut self, index: usize) -> Result<DynamicValueMut<'_>, String> {
        if index >= self.length {
            return Err(format!("sequence index {index} is out of bounds"));
        }
        self.buffer
            .as_mut()
            .expect("nonempty sequence")
            .view_mut(index)
    }
    fn borrows(&self) -> Rc<SequenceBorrowLedger> {
        self.borrows.clone()
    }
    fn drain(&mut self) -> Result<OwnedElements, String> {
        self.available()?;
        if let Some(buffer) = &self.buffer {
            buffer.check_complete_prefix(self.length)?;
        }
        let item = self.item_layout()?;
        let length = std::mem::take(&mut self.length);
        self.borrows.set_length(0)?;
        match self.buffer.take() {
            Some(buffer) => (*buffer).into_elements(length),
            None => OwnedElements::from_values(item, []),
        }
    }
}

impl SequenceStorage for Contiguous {
    fn insert(&mut self, index: usize, value: DynamicValue) -> Result<(), String> {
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
        buffer.move_within(index..self.length, index + 1)?;
        buffer.write(index, value)?;
        self.length = length;
        self.borrows.set_length(length)
    }
    fn remove(&mut self, index: usize) -> Result<DynamicValue, String> {
        self.available()?;
        if index >= self.length {
            return Err(format!("sequence index {index} is out of bounds"));
        }
        let buffer = self.buffer.as_mut().expect("nonempty sequence");
        let value = buffer.take(index)?;
        buffer.move_within(index + 1..self.length, index)?;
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
        let value = buffer.take(index)?;
        let last = self.length - 1;
        if index != last {
            buffer.move_within(last..self.length, index)?;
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
            self.buffer
                .as_mut()
                .expect("nonempty sequence")
                .drop_slot(self.length)?;
        }
        Ok(())
    }
    fn swap(&mut self, left: usize, right: usize) -> Result<(), String> {
        self.available()?;
        if left >= self.length || right >= self.length {
            return Err("sequence swap index is out of bounds".into());
        }
        self.buffer
            .as_mut()
            .expect("nonempty sequence")
            .swap(left, right)
    }
}
