//! Inspect live native leaves without copying or decoding the owning value.

use super::{DropKind, DynamicLayout, DynamicValueRef};
use rils_syntax::Type;
use std::collections::HashSet;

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
        self.visit_leaves(predicate)
    }

    /// Visit the types of live Rust leaves once each. A homogeneous sequence can
    /// stop as soon as every possible inline leaf type has actually been seen.
    /// Deferred children are discovered through populated slots only.
    pub fn visit_leaf_types(
        &self,
        visit: impl FnMut(&Type) -> Result<(), String>,
    ) -> Result<(), String> {
        self.visit_leaves(&mut LeafTypes {
            seen: HashSet::new(),
            visit,
        })?;
        Ok(())
    }

    fn visit_leaves<V: LeafVisitor + ?Sized>(&self, visitor: &mut V) -> Result<bool, String> {
        let (_, layout, state) = self.root.project_slot(&self.path)?;
        match &layout.drop_kind {
            DropKind::Rust { .. } => visitor.leaf(self.clone(), &layout),
            DropKind::Option { .. } => {
                if self.option_is_some()? {
                    self.option_item()?.visit_leaves(visitor)
                } else {
                    Ok(false)
                }
            }
            DropKind::Variant(_) => self.variant_payload()?.visit_leaves(visitor),
            DropKind::Record(_) | DropKind::Array { .. } => {
                for index in 0..layout.field_count().expect("inline aggregate") {
                    // Ownership state is separate from the field payload.
                    if state.child(super::DynamicPathStep::Field(index)).is_live()
                        && self.field(index)?.visit_leaves(visitor)?
                    {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            DropKind::Sequence { .. } => {
                let length = self.sequence_len()?;
                for index in 0..length {
                    let child = self.sequence_item(index)?;
                    if child.visit_leaves(visitor)? {
                        return Ok(true);
                    }
                    if index + 1 < length && visitor.covers_item(&child)? {
                        break;
                    }
                }
                Ok(false)
            }
        }
    }
}

trait LeafVisitor {
    fn leaf(&mut self, view: DynamicValueRef<'_>, layout: &DynamicLayout) -> Result<bool, String>;
    fn covers_item(&self, _: &DynamicValueRef<'_>) -> Result<bool, String> {
        Ok(false)
    }
}

impl LeafVisitor for dyn FnMut(DynamicValueRef<'_>) -> Result<bool, String> + '_ {
    fn leaf(&mut self, view: DynamicValueRef<'_>, _: &DynamicLayout) -> Result<bool, String> {
        self(view)
    }
}

struct LeafTypes<F> {
    seen: HashSet<Type>,
    visit: F,
}

impl<F: FnMut(&Type) -> Result<(), String>> LeafVisitor for LeafTypes<F> {
    fn leaf(&mut self, _: DynamicValueRef<'_>, layout: &DynamicLayout) -> Result<bool, String> {
        if self.seen.insert(layout.rils_type().clone()) {
            (self.visit)(layout.rils_type())?;
        }
        Ok(false)
    }

    fn covers_item(&self, item: &DynamicValueRef<'_>) -> Result<bool, String> {
        Ok(self.covers_inline(item.layout()?.as_ref()))
    }
}

impl<F> LeafTypes<F> {
    fn covers_inline(&self, layout: &DynamicLayout) -> bool {
        match &layout.drop_kind {
            DropKind::Rust { .. } => self.seen.contains(layout.rils_type()),
            DropKind::Record(record) => record
                .fields
                .iter()
                .all(|field| self.covers_inline(field.layout())),
            DropKind::Array { item, length, .. } => *length == 0 || self.covers_inline(item),
            DropKind::Option { item, .. } => self.covers_inline(item),
            DropKind::Variant(variant) => variant
                .alternatives
                .iter()
                .all(|item| self.covers_inline(item)),
            DropKind::Sequence { .. } => false,
        }
    }
}
