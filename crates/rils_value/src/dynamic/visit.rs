//! Inspect live native leaves without copying or decoding the owning value.

use super::{DropKind, DynamicValueRef};

impl DynamicValueRef<'_> {
    /// Check the owner's initialization state of the active composition. An empty
    /// Option and inactive enum alternatives do not contain moved fields.
    pub fn is_partially_moved(&self) -> Result<bool, String> {
        let (_, layout, state) = self.root.project_slot(&self.path)?;
        if state.is_full() && !layout.has_sequence_children() {
            return Ok(false);
        }
        match &layout.drop_kind {
            DropKind::Rust { .. } => Ok(false),
            DropKind::Option { .. } => {
                Ok(self.option_is_some()? && self.option_item()?.is_partially_moved()?)
            }
            DropKind::Variant(_) => self.variant_payload()?.is_partially_moved(),
            DropKind::Record(_) | DropKind::Array { .. } => {
                for index in 0..layout.field_count().expect("inline aggregate") {
                    // Never project a field that the owner marks empty.
                    if !state.child(super::DynamicPathStep::Field(index)).is_live()
                        || self.field(index)?.is_partially_moved()?
                    {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            DropKind::Sequence { .. } => {
                for index in 0..self.sequence_len()? {
                    if self.sequence_item(index)?.is_partially_moved()? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    /// Apply a predicate to live Rust leaves. Inactive branches and moved
    /// fields are skipped; the traversal stops at the first matching leaf.
    pub fn any_leaf(
        &self,
        predicate: &mut dyn FnMut(DynamicValueRef<'_>) -> Result<bool, String>,
    ) -> Result<bool, String> {
        let (_, layout, state) = self.root.project_slot(&self.path)?;
        match &layout.drop_kind {
            DropKind::Rust { .. } => predicate(self.root.view_path(&self.path)?),
            DropKind::Option { .. } => {
                if self.option_is_some()? {
                    self.option_item()?.any_leaf(predicate)
                } else {
                    Ok(false)
                }
            }
            DropKind::Variant(_) => self.variant_payload()?.any_leaf(predicate),
            DropKind::Record(_) | DropKind::Array { .. } => {
                for index in 0..layout.field_count().expect("inline aggregate") {
                    // Ownership state is separate from the field payload.
                    if state.child(super::DynamicPathStep::Field(index)).is_live()
                        && self.field(index)?.any_leaf(predicate)?
                    {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            DropKind::Sequence { .. } => {
                for index in 0..self.sequence_len()? {
                    if self.sequence_item(index)?.any_leaf(predicate)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }
}
