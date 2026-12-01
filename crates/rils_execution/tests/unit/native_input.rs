use super::*;
use crate::value::{NativeObject, NativeType, ReferenceValue};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct Tracked(Rc<Cell<usize>>);
impl Drop for Tracked {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}
impl NativeInput for Tracked {
    fn input_type() -> crate::Type {
        crate::Type::named("InputOnly")
    }
    fn decode(value: rils_value::DynamicValue) -> Result<Self, String> {
        rils_stdlib::native::bridge::check_input::<Self>(&value)?;
        value.into_rust().map_err(|failure| failure.1)
    }
}

fn value(drops: &Rc<Cell<usize>>, composed: bool) -> Value {
    let native = NativeObject::new(
        Rc::new(NativeType::new::<Tracked>(Tracked::input_type())),
        Tracked(drops.clone()),
    )
    .unwrap();
    if composed {
        crate::value::record_codec::from_native(native.into_dynamic().map_err(|e| e.1).unwrap())
            .unwrap()
    } else {
        native.into()
    }
}

#[test]
fn owned_input_moves_non_clone_native_leaves_and_rejects_shared_owners() {
    for composed in [false, true] {
        let drops = Rc::new(Cell::new(0));
        let input = value(&drops, composed);
        let alias = input.clone();
        assert!(owned::<Tracked>(input).is_err());
        assert_eq!(drops.get(), 0);
        let decoded = owned::<Tracked>(alias).unwrap();
        assert_eq!(drops.get(), 0);
        drop(decoded);
        assert_eq!(drops.get(), 1);
    }
}

#[test]
fn input_refuses_to_move_a_lexical_reference_and_copy_reads_keep_the_owner() {
    use crate::environment::StorageSlot;
    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    slot.borrow_mut()
        .initialize(crate::value::native_i32(42).into());
    let reference =
        Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), false)));
    assert_eq!(copy::<i32>(&reference).unwrap(), 42);
    assert!(owned::<i32>(reference).unwrap_err().contains("reference"));
    assert_eq!(copy::<i32>(&slot.borrow().read().unwrap()).unwrap(), 42);
}
