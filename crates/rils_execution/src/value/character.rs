//! Native storage for the built-in character type.

use std::rc::Rc;

use super::{NativeObject, NativeType, Value};
use crate::Type;

thread_local! {
    static DESCRIPTOR: Rc<NativeType> = Rc::new(
        NativeType::new::<char>(Type::Char).with_copy::<char>(),
    );
}

pub fn native_char(value: char) -> NativeObject {
    NativeObject::new(DESCRIPTOR.with(Rc::clone), value)
        .expect("character descriptor matches its Rust payload")
}

pub fn char_payload(value: &Value) -> Option<char> {
    match value {
        Value::Native(object) if object.descriptor().rils_type() == &Type::Char => {
            object.with::<char, _>(|value| *value).ok()
        }
        _ => None,
    }
}
