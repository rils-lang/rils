//! References use the same native leaf layout standalone and inside aggregates.
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use rils_value::{DynamicLayout, DynamicType, DynamicValue};

use super::{ReferenceValue, Value};
use crate::Type;

// Keep repeated reference types hot without retaining every type seen by a long-lived host.
const LAYOUT_CAPACITY: usize = 32;
thread_local! {
    static LAYOUTS: RefCell<VecDeque<Rc<DynamicLayout>>> = const { RefCell::new(VecDeque::new()) };
}

impl ReferenceValue {
    pub(in crate::value) fn handle_layout(mutable: bool, referent: &Type) -> Rc<DynamicLayout> {
        let build = || {
            let rils_ty = Type::Reference {
                mutable,
                inner: Box::new(referent.clone()),
            };
            if mutable {
                DynamicLayout::of::<Rc<Self>>(rils_ty)
            } else {
                DynamicLayout::copy_handle_of::<Rc<Self>>(rils_ty)
            }
        };
        // During thread-local teardown a host destructor may still construct a handle.
        LAYOUTS
            .try_with(|cache| {
                let mut layouts = cache.borrow_mut();
                let position = layouts.iter().position(|layout| {
                    matches!(layout.rils_type(), Type::Reference { mutable: mode, inner }
                    if *mode == mutable && inner.as_ref() == referent)
                });
                let layout = match position {
                    Some(0) => return layouts[0].clone(),
                    Some(index) => layouts.remove(index).expect("position is in the cache"),
                    None => {
                        if layouts.len() == LAYOUT_CAPACITY {
                            layouts.pop_back();
                        }
                        build()
                    }
                };
                layouts.push_front(layout.clone());
                layout
            })
            .unwrap_or_else(|_| build())
    }
}

impl Value {
    /// Creates a zero-copy static `&str` value (e.g. from a string literal).
    pub fn from_static_str(text: impl Into<Rc<str>>) -> Self {
        Self::from_reference(Rc::new(ReferenceValue::new_static_str(text)))
    }

    pub fn from_reference(reference: Rc<ReferenceValue>) -> Self {
        // A place may temporarily have no readable payload (for example after
        // a move). The lease still exists and subsequent access reports that
        // error; inspecting or copying a handle must not dereference it.
        let layout_for = |ty: &Type| ReferenceValue::handle_layout(reference.mutable, ty);
        let layout = reference
            .with_referent_type(layout_for)
            .unwrap_or_else(|_| layout_for(&Type::Unknown));
        let value = DynamicValue::from_rust(layout.clone(), reference)
            .expect("reference layout matches its lease handle");
        // DynamicType can acquire owner-specific metadata even when the layout is shared.
        Self::Dynamic(
            super::super::DynamicObject::new(Rc::new(DynamicType::new(layout)), value)
                .expect("reference descriptor matches its native payload"),
        )
    }

    /// Copy the lexical lease handle, never the referent or its native bytes.
    pub fn as_reference(&self) -> Option<Rc<ReferenceValue>> {
        let Self::Dynamic(object) = self else {
            return None;
        };
        if !object
            .descriptor()
            .layout()
            .is_rust_type::<Rc<ReferenceValue>>()
        {
            return None;
        }
        object
            .with(|value| value.view().with_rust::<Rc<ReferenceValue>, _>(Rc::clone))
            .ok()?
            .ok()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/reference_layout_cache.rs"]
mod tests;
