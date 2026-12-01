//! An owning cursor over the original allocation and its remaining live range.
use super::{DynamicLayout, DynamicValue, DynamicValueRef, InitState, ValueBuffer};
use std::rc::Rc;

pub struct OwnedElements {
    value: DynamicValue,
    next: usize,
    length: usize,
    item: Rc<DynamicLayout>,
}

impl OwnedElements {
    pub(super) fn from_buffer(
        value: DynamicValue,
        item: Rc<DynamicLayout>,
        length: usize,
    ) -> Result<Self, String> {
        value.check_complete_array_prefix(length)?;
        if value.has_active_references()? {
            return Err("cannot iterate a referenced buffer".into());
        }
        Ok(Self {
            item,
            value,
            next: 0,
            length,
        })
    }

    /// Transfer an exact-size boundary input into one allocation. A lying size
    /// hint is checked by the slot API and never authorizes unchecked writes.
    pub fn from_values<I>(item: Rc<DynamicLayout>, values: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = DynamicValue>,
        I::IntoIter: ExactSizeIterator,
    {
        let values = values.into_iter();
        let mut buffer = ValueBuffer::new(item, values.len())?;
        let mut length = 0;
        for value in values {
            if value.view().is_partially_moved()? {
                return Err("cannot iterate partially moved native elements".into());
            }
            if value.has_active_references()? {
                return Err("cannot transfer referenced cursor elements".into());
            }
            buffer.write(length, value)?;
            length += 1;
        }
        buffer.into_elements(length)
    }

    pub fn from_array(mut value: DynamicValue, item: Rc<DynamicLayout>) -> Result<Self, String> {
        let rils_syntax::Type::Array { length, .. } = value.descriptor().rils_type() else {
            return Err("cursor requires array storage".into());
        };
        let length = *length;
        if !value
            .descriptor()
            .array_item()
            .ok_or("array has no item layout")?
            .compatible_with(&item)
        {
            return Err("array element has a different layout".into());
        }
        if value.has_active_references()? {
            return Err("cannot iterate a referenced array".into());
        }
        if value.view().is_partially_moved()? {
            return Err("cannot iterate a partially moved array".into());
        }
        value.state = InitState::prefix(length);
        let item = value.descriptor().array_item().expect("validated array");
        Ok(Self {
            item,
            value,
            next: 0,
            length,
        })
    }

    pub fn item_layout(&self) -> &Rc<DynamicLayout> {
        &self.item
    }
    pub fn any_remaining(
        &self,
        mut predicate: impl FnMut(DynamicValueRef<'_>) -> Result<bool, String>,
    ) -> Result<bool, String> {
        for index in self.next..self.length {
            if predicate(self.value.view().field(index)?)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub fn has_active_references(&self) -> bool {
        self.value.has_active_references().unwrap_or(true)
    }
}

impl Iterator for OwnedElements {
    type Item = Result<DynamicValue, String>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.next == self.length {
            return None;
        }
        let result = self.value.take_field(self.next);
        self.next += 1;
        Some(result)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let length = self.length - self.next;
        (length, Some(length))
    }
}
impl ExactSizeIterator for OwnedElements {}
impl std::iter::FusedIterator for OwnedElements {}
