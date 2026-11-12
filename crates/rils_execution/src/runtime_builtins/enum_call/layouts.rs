//! Call-local layout identities, seeded from the original aggregate storage.
use std::{cell::RefCell, collections::HashMap, rc::Rc};

use rils_value::DynamicLayout;

use crate::Type;

#[derive(Default)]
pub(super) struct Layouts(RefCell<HashMap<Type, Rc<DynamicLayout>>>);

impl Layouts {
    pub(super) fn get(&self, ty: &Type) -> Option<Rc<DynamicLayout>> {
        self.0.borrow().get(ty).cloned()
    }

    pub(super) fn inline_snapshot(&self) -> HashMap<Type, Rc<DynamicLayout>> {
        self.0
            .borrow()
            .iter()
            .filter(|(_, layout)| inline_only(layout))
            .map(|(ty, layout)| (ty.clone(), layout.clone()))
            .collect()
    }

    pub(super) fn retain(&self, layout: Rc<DynamicLayout>) -> Result<(), String> {
        let ty = layout.rils_type();
        if !ty.is_concrete_type() {
            return Ok(());
        }
        if let Some(existing) = self.get(ty) {
            return if existing.compatible_with(&layout) {
                Ok(())
            } else {
                Err(format!("conflicting native layouts for {ty}"))
            };
        }
        self.0.borrow_mut().insert(ty.clone(), layout.clone());
        // Inline children are already resolved. Do not force deferred sequence
        // elements: recursive handles need only their outer layout here.
        if let Some(item) = layout.option_item().or_else(|| layout.array_item()) {
            self.retain(item)?;
        }
        if let Some(fields) = layout.record_fields() {
            for field in fields {
                self.retain(field.layout_handle())?;
            }
        }
        if let Some(alternatives) = layout.variant_alternatives() {
            for alternative in alternatives {
                self.retain(alternative)?;
            }
        }
        Ok(())
    }
}

fn inline_only(layout: &DynamicLayout) -> bool {
    if layout.is_sequence() {
        return false;
    }
    if let Some(item) = layout.option_item().or_else(|| layout.array_item()) {
        return inline_only(&item);
    }
    if let Some(fields) = layout.record_fields() {
        return fields.iter().all(|field| inline_only(field.layout()));
    }
    if let Some(alternatives) = layout.variant_alternatives() {
        return alternatives.iter().all(|layout| inline_only(layout));
    }
    true
}
