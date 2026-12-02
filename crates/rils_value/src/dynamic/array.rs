//! Fixed arrays share one element descriptor and an aligned stride.
use std::{alloc::Layout, rc::Rc};

use rils_syntax::Type;

use super::{DropKind, DynamicLayout, LayoutNode};

impl super::DynamicValue {
    pub(super) fn check_complete_array_prefix(&self, length: usize) -> Result<(), String> {
        self.ensure_initialized()?;
        let DropKind::Array {
            item,
            length: capacity,
            ..
        } = &self.descriptor.drop_kind
        else {
            return Err("buffer requires array layout".into());
        };
        if length > *capacity {
            return Err("buffer length exceeds its allocation".into());
        }
        if !item.has_sequence_children() && self.state.has_complete_prefix(length) {
            return Ok(());
        }
        for index in 0..length {
            if self.view().field(index)?.is_partially_moved()? {
                return Err("cannot iterate partially moved native elements".into());
            }
        }
        Ok(())
    }
}

impl DynamicLayout {
    pub fn array(item: Rc<Self>, length: usize) -> Result<Rc<Self>, String> {
        let stride = item.layout.pad_to_align().size();
        let size = stride
            .checked_mul(length)
            .ok_or("array exceeds the address space")?;
        let layout = Layout::from_size_align(size, item.layout.align())
            .map_err(|_| "array exceeds the address space")?;
        Ok(Self::from_node(LayoutNode {
            rils_type: Type::Array {
                element: Box::new(item.rils_type.clone()),
                length,
            },
            layout,
            copy: item.copy,
            bitwise_copy: item.bitwise_copy,
            drop_kind: DropKind::Array {
                item,
                length,
                stride,
            },
        }))
    }

    pub fn array_item(&self) -> Option<Rc<Self>> {
        match &self.drop_kind {
            DropKind::Array { item, .. } => Some(item.retained()),
            _ => None,
        }
    }

    pub fn array_stride(&self) -> Option<usize> {
        match &self.drop_kind {
            DropKind::Array { stride, .. } => Some(*stride),
            _ => None,
        }
    }

    /// Number of inline fields or fixed array slots, without expanding arrays.
    pub fn field_count(&self) -> Option<usize> {
        match &self.drop_kind {
            DropKind::Record(record) => Some(record.fields.len()),
            DropKind::Array { length, .. } => Some(*length),
            _ => None,
        }
    }

    pub fn field_layout(&self, index: usize) -> Result<Rc<Self>, String> {
        self.field_slot(index).map(|(_, layout)| layout)
    }

    pub(super) fn field_slot(&self, index: usize) -> Result<(usize, Rc<Self>), String> {
        match &self.drop_kind {
            DropKind::Record(record) => {
                let field = record.field(index)?;
                Ok((field.offset(), field.layout_handle()))
            }
            DropKind::Array {
                item,
                length,
                stride,
            } if index < *length => Ok((index * stride, item.retained())),
            _ => Err(format!(
                "inline field index {index} is out of bounds for {}",
                self.rils_type
            )),
        }
    }
}
