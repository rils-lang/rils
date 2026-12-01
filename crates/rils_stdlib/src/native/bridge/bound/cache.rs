//! Context-local caches distinguish the concrete language layout of a carrier.
use std::{
    any::{Any, TypeId},
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
};

use super::{BoundContext, BoundNative, BoundPlan, DynamicLayout, Type};

struct Entry {
    layout: Rc<DynamicLayout>,
    plan: Rc<dyn Any>,
}

#[derive(Default)]
pub struct BoundPlans {
    entries: RefCell<HashMap<TypeId, Vec<Entry>>>,
    preparing: RefCell<Vec<(TypeId, Type)>>,
}

impl BoundPlans {
    pub fn plan<T: BoundNative>(
        &self,
        layout: Rc<DynamicLayout>,
        context: &impl BoundContext,
    ) -> Result<Rc<BoundPlan<T>>, String> {
        if !layout.rils_type().is_concrete_type() {
            return Err("bound conversion requires a complete language type".into());
        }
        let identity = TypeId::of::<T>();
        if let Some(plan) = self.entries.borrow().get(&identity).and_then(|entries| {
            entries
                .iter()
                .find(|entry| entry.layout.compatible_with(&layout))
                .map(|entry| entry.plan.clone())
        }) {
            return plan
                .downcast()
                .map_err(|_| "conflicting bound conversion cache entry".into());
        }
        let key = (identity, layout.rils_type().clone());
        if self.preparing.borrow().contains(&key) {
            return Err(format!(
                "recursive bound conversion needs an indirect carrier: {}",
                layout.rils_type()
            ));
        }
        self.preparing.borrow_mut().push(key);
        let _preparing = Preparing(&self.preparing);
        let plan = Rc::new(T::bind(layout.clone(), context)?);
        if !layout.compatible_with(plan.layout()) {
            return Err("bound converter prepared a conflicting layout".into());
        }
        self.entries
            .borrow_mut()
            .entry(identity)
            .or_default()
            .push(Entry {
                layout,
                plan: plan.clone(),
            });
        Ok(plan)
    }
}

struct Preparing<'a>(&'a RefCell<Vec<(TypeId, Type)>>);

impl Drop for Preparing<'_> {
    fn drop(&mut self) {
        self.0.borrow_mut().pop();
    }
}
