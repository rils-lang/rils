use rils::{Value, compile, eval_value};

fn assert_both(source: &str, expected: Value) {
    assert_eq!(eval_value(source).unwrap(), expected);
    let module = compile(source).unwrap();
    assert_eq!(module.execute_value().unwrap(), expected);
    let loaded = rils::BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.execute_value().unwrap(), expected);
}

#[test]
fn box_construction_infers_or_accepts_the_type_argument() {
    assert_both(
        "Box::new(42).into_inner()",
        Value::from(rils::value::native_i32(42)),
    );
    assert_both(
        "Box::<i32>::new(42).into_inner()",
        Value::from(rils::value::native_i32(42)),
    );
}

#[test]
fn explicit_box_type_arguments_are_checked() {
    let source = "Box::<string>::new(42)";
    assert!(compile(source).is_err());
    assert!(eval_value(source).is_err());
}

#[test]
fn box_moves_non_copy_string_values() {
    assert_both(
        "let value: string = \"hello\".to_string(); Box::new(value).into_inner()",
        Value::from(rils::value::native_string("hello")),
    );
}

#[test]
fn box_moves_composite_values() {
    assert_both(
        "let item = Box::new(Some(42)); item.into_inner().unwrap()",
        Value::from(rils::value::native_i32(42)),
    );
    assert_both(
        "let values: Vec<i32> = Vec::from([1, 2]); Box::new(values).into_inner().len()",
        Value::from(rils::value::native_usize(2)),
    );
}

#[test]
fn box_moves_user_enum_values() {
    let source = r#"
        enum Status { Ready(i32), Waiting }
        let value: Status = Status::Ready(42);
        let restored: Status = Box::new(value).into_inner();
        match restored { Status::Ready(number) => number, Status::Waiting => 0 }
    "#;
    assert_both(source, Value::from(rils::value::native_i32(42)));
}

#[test]
fn box_handles_absent_user_values() {
    let source = r#"
        struct Item { value: i32 }
        let absent: Option<Item> = None;
        Box::new(absent).into_inner().is_none()
    "#;
    assert_both(source, Value::from(rils::value::native_bool(true)));
}

#[test]
fn box_supports_recursive_user_structs() {
    let source = r#"
        struct Node { value: i32, next: Option<Box<Node>> }
        let tail: Node = Node { value: 42, next: None };
        let restored: Node = Box::new(tail).into_inner();
        restored.value
    "#;
    assert_both(source, Value::from(rils::value::native_i32(42)));
}

#[test]
fn box_moves_through_recursive_optional_fields() {
    let source = include_str!("fixtures/native_box_recursive.rils");
    assert_both(source, Value::from(rils::value::native_i32(42)));
}

#[test]
fn box_deref_and_deref_mut_match_interpreter_vm_and_loaded_bytecode() {
    let source = include_str!("fixtures/box_deref.rils");
    assert_both(source, Value::from(rils::value::native_bool(true)));
}

#[test]
fn box_deref_enforces_mutability_borrows_copy_and_escape_rules() {
    for (name, source, expected) in [
        (
            "immutable box write",
            include_str!("fixtures/box_deref_immutable_write.rils"),
            "immutable",
        ),
        (
            "shared ref to box write",
            include_str!("fixtures/box_deref_shared_ref_write.rils"),
            "immutable",
        ),
        (
            "non-Copy move out of Box",
            include_str!("fixtures/box_deref_non_copy_move.rils"),
            "non-Copy",
        ),
        (
            "write through Box while &*b is live",
            include_str!("fixtures/box_deref_borrow_conflict.rils"),
            "borrowed",
        ),
        (
            "into_inner while &*b is live",
            include_str!("fixtures/box_deref_move_while_borrowed.rils"),
            "referenced",
        ),
        (
            "returning &*b of local Box",
            include_str!("fixtures/box_deref_escape_local.rils"),
            "cannot be returned",
        ),
        (
            "returning &*b of local Box<&T>",
            include_str!("fixtures/box_deref_escape_box_of_ref.rils"),
            "cannot be returned",
        ),
        (
            "mutating &mut T inside immutable Box<&mut T>",
            include_str!("fixtures/box_deref_immutable_inner_mut_ref.rils"),
            "immutable",
        ),
        (
            "mutating Deref-only wrapper without DerefMut",
            include_str!("fixtures/box_deref_without_deref_mut.rils"),
            "immutable",
        ),
    ] {
        let interpreted = eval_value(source)
            .err()
            .unwrap_or_else(|| panic!("interpreter should reject {name}"));
        let compiled = compile(source)
            .err()
            .unwrap_or_else(|| panic!("compiler should reject {name}"));
        assert!(
            interpreted.to_string().contains(expected),
            "interpreter ({name}) error `{interpreted}` did not contain `{expected}`"
        );
        assert!(
            compiled.to_string().contains(expected),
            "compiler ({name}) error `{compiled}` did not contain `{expected}`"
        );
    }
}
