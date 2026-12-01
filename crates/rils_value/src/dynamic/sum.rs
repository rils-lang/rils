//! Transfer the active payload and its ownership state out of a sum.

use std::ptr;

use super::{DropKind, DynamicPathStep, DynamicValue};

impl DynamicValue {
    /// Transfer the active child without cloning. The source becomes moved and
    /// rejects subsequent reads. Any live reference into it prevents the move.
    /// The returned index is 0 for Some and the active tag for a variant.
    pub fn take_active_payload(&mut self) -> Result<Option<(usize, Self)>, String> {
        self.ensure_initialized()?;
        self.check_path_move(&[])?;
        if self.view().is_partially_moved()? {
            return Err("cannot move a partially moved sum payload".into());
        }
        self.move_active_sum_payload()
    }

    /// Consume the root and retain the active child's move state. The parent
    /// has no other active child that needs a partial-move entry.
    pub(super) fn move_active_sum_payload(&mut self) -> Result<Option<(usize, Self)>, String> {
        let (index, child, offset, step) = match &self.descriptor.drop_kind {
            DropKind::Option { item, item_offset } => {
                if !self.is_some()? {
                    self.state = super::InitState::Empty;
                    return Ok(None);
                }
                (0, item.clone(), *item_offset, DynamicPathStep::Some)
            }
            DropKind::Variant(variant) => {
                let index = self.variant_index()?;
                let child = variant
                    .alternatives
                    .get(index)
                    .ok_or("variant tag is out of bounds")?
                    .clone();
                (
                    index,
                    child,
                    variant.payload_offset,
                    DynamicPathStep::Variant(index),
                )
            }
            _ => return Err("value is not a sum".into()),
        };
        let mut payload = Self::uninitialized(child);
        // SAFETY: the active tag identifies these aligned bytes. The fresh
        // destination receives their drop state and the parent becomes empty.
        unsafe {
            ptr::copy_nonoverlapping(
                self.storage.pointer().add(offset),
                payload.storage.pointer_mut(),
                payload.storage.size(),
            );
        }
        payload.state = std::mem::take(&mut self.state).consume_child(step);
        Ok(Some((index, payload)))
    }
}
