//! Backend-neutral native call handles. Concrete targets own their metadata.
use std::{any::Any, cell::RefCell, collections::HashSet, rc::Rc};

use rils_value::{DynamicLayout, DynamicType, DynamicValue};

use super::{DynamicObject, Value};
use crate::{Type, environment::EnvironmentRef};

mod targets;
pub use rils_frontend::semantic::CallableKind;

/// Shared by aliases of a consuming closure; failure cannot restore ownership.
#[derive(Clone, Default)]
pub struct InvocationState(Rc<std::cell::Cell<bool>>);

impl InvocationState {
    pub fn begin(&self, kind: CallableKind) -> Result<(), &'static str> {
        if kind == CallableKind::Once && self.0.replace(true) {
            Err("FnOnce callable has already been consumed")
        } else {
            Ok(())
        }
    }
}

thread_local! {
    static MUTABLE_REFERENCE_SCAN: RefCell<HashSet<*const ()>> = RefCell::new(HashSet::new());
}

struct MutableReferenceScan(*const ());

impl Drop for MutableReferenceScan {
    fn drop(&mut self) {
        MUTABLE_REFERENCE_SCAN.with(|visited| visited.borrow_mut().remove(&self.0));
    }
}

/// Execution backends dispatch supported concrete targets. This interface
/// describes storage and captured values without depending on either backend.
pub trait CallTarget: Any {
    fn capability(&self) -> CallableKind {
        CallableKind::Once
    }
    fn is_copy(&self) -> bool {
        true
    }
    fn signature(&self) -> Option<Type>;
    fn description(&self) -> String;
    fn visit_values(&self, _visit: &mut dyn FnMut(&Value)) {}
}

#[derive(Clone)]
pub struct Callable(Rc<dyn CallTarget>);

impl Callable {
    /// Whether two imported bindings refer to the same callable allocation.
    pub fn same_target(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub fn capability(&self) -> CallableKind {
        self.0.capability()
    }
    pub(crate) fn is_copy(&self) -> bool {
        self.capability().is_repeatable() && self.0.is_copy()
    }
    pub fn downcast<T: CallTarget>(&self) -> Option<Rc<T>> {
        let target: Rc<dyn Any> = self.0.clone();
        target.downcast().ok()
    }

    pub fn description(&self) -> String {
        self.0.description()
    }

    pub(crate) fn into_value(self) -> Value {
        let ty = self.0.signature().unwrap_or_else(Type::opaque_function);
        let layout = DynamicLayout::copy_handle_of::<Self>(ty);
        let value = DynamicValue::from_rust(layout.clone(), self)
            .expect("callable layout matches its registered handle");
        Value::Dynamic(
            DynamicObject::new(Rc::new(DynamicType::new(layout)), value)
                .expect("callable descriptor matches its native payload"),
        )
    }

    pub(crate) fn contains_reference(&self) -> bool {
        let mut found = false;
        self.0
            .visit_values(&mut |value| found |= value.contains_reference());
        found
    }

    pub(crate) fn contains_mutable_reference(&self) -> bool {
        let identity = Rc::as_ptr(&self.0).cast::<()>();
        if !MUTABLE_REFERENCE_SCAN.with(|visited| {
            let mut visited = visited.borrow_mut();
            visited.len() < 256 && visited.insert(identity)
        }) {
            return true;
        }
        let _scan = MutableReferenceScan(identity);
        let mut found = false;
        self.0
            .visit_values(&mut |value| found |= value.contains_mutable_reference());
        found
    }

    pub(crate) fn contains_local_reference(&self, environment: &EnvironmentRef) -> bool {
        let mut found = false;
        self.0
            .visit_values(&mut |value| found |= value.contains_local_reference(environment));
        found
    }
}

impl Value {
    pub fn from_callable<T: CallTarget>(target: Rc<T>) -> Self {
        Callable(target).into_value()
    }

    pub fn callable(&self) -> Option<Callable> {
        let Self::Dynamic(object) = self else {
            return None;
        };
        if !object.descriptor().layout().is_rust_type::<Callable>() {
            return None;
        }
        object
            .with(|value| value.view().with_rust::<Callable, _>(Clone::clone))
            .ok()?
            .ok()
    }

    pub fn as_callable<T: CallTarget>(&self) -> Option<Rc<T>> {
        self.callable()?.downcast()
    }

    pub fn into_callable<T: CallTarget>(self) -> Result<Rc<T>, Box<Self>> {
        match self.as_callable::<T>() {
            Some(target) => {
                drop(self);
                Ok(target)
            }
            None => Err(Box::new(self)),
        }
    }
}
