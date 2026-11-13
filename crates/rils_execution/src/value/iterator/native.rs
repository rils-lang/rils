//! Publish cursor storage using its declaration-generated native registration.
use std::rc::Rc;

use super::NativeCursor;
use crate::{
    Type, Value,
    value::{BytecodeIteratorValue, NativeChildren, NativeObject, NativeType},
};

impl Value {
    pub fn from_cursor(ty: Type, cursor: NativeCursor) -> Result<Self, String> {
        if !ty.is_concrete_type() {
            return Err(format!("cursor storage requires a concrete type: {ty}"));
        }
        let item = crate::runtime_builtins::cursor::item_type(&ty)
            .ok_or_else(|| format!("{ty} has no declared cursor storage"))?;
        if &item != cursor.item_type() {
            return Err(format!(
                "cursor for {ty} expects {item} items, found {}",
                cursor.item_type()
            ));
        }
        let descriptor = crate::runtime_builtins::cursor::descriptor(&ty)?;
        NativeObject::new(descriptor, cursor).map(Self::Native)
    }

    pub fn from_bytecode_iterator(iterator: BytecodeIteratorValue) -> Self {
        let ty = iterator
            .storage
            .borrow()
            .read()
            .ok()
            .and_then(|value| Type::of_value(&value))
            .expect("script iterator retains its concrete receiver type");
        let descriptor =
            NativeType::new::<BytecodeIteratorValue>(ty).with_children::<BytecodeIteratorValue>();
        Self::Native(
            NativeObject::new(Rc::new(descriptor), iterator)
                .expect("matching native iterator registration"),
        )
    }
}

impl NativeChildren<Value> for BytecodeIteratorValue {
    fn visit_values(&self, visit: &mut dyn FnMut(&Value)) {
        if let Ok(value) = self.storage.borrow().read() {
            visit(&value);
        }
    }
}
