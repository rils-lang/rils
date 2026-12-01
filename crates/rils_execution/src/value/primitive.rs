//! Unit and boolean values share the native scalar storage model.

use std::rc::Rc;

use super::{NativeObject, NativeType, Value};
use crate::Type;

thread_local! {
    static UNIT: Rc<NativeType> = Rc::new(
        NativeType::new::<()>(Type::Unit).with_copy::<()>(),
    );
    static BOOL: Rc<NativeType> = Rc::new(
        NativeType::new::<bool>(Type::Bool).with_copy::<bool>(),
    );
}

impl Value {
    pub fn is_unit(&self) -> bool {
        matches!(self, Self::Native(object) if object.descriptor().rils_type() == &Type::Unit)
    }
}

pub fn native_unit() -> NativeObject {
    NativeObject::new(UNIT.with(Rc::clone), ()).expect("unit descriptor matches its Rust payload")
}

pub fn native_bool(value: bool) -> NativeObject {
    NativeObject::new(BOOL.with(Rc::clone), value)
        .expect("bool descriptor matches its Rust payload")
}
