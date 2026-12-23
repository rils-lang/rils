use rils::{BytecodeModule, Value, compile, eval_value};

#[test]
fn fixed_arrays_keep_sequence_methods_without_an_array_type() {
    let source = r#"
        let values: [i32; 3] = [1, 2, 3];
        values.len() + values.into_iter().count()
    "#;
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_usize(6))
    );
    assert_eq!(
        compile(source).unwrap().execute_value().unwrap(),
        Value::from(rils::value::native_usize(6))
    );
}

#[test]
fn arrays_and_slices_share_read_only_sequence_methods() {
    let source = r#"
        fn inspect(values: &[i32]) -> bool {
            let needle = 2i32;
            !values.is_empty() && values.contains(&needle) && values.iter().count() == 3usize
        }
        let values: [i32; 3] = [1, 2, 3];
        let needle = 2i32;
        inspect(&values) && values.len() == 3usize && values.contains(&needle)
    "#;
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_bool(true))
    );
    assert_eq!(
        compile(source).unwrap().execute_value().unwrap(),
        Value::from(rils::value::native_bool(true))
    );
}

#[test]
fn borrowed_arrays_cannot_use_consuming_iteration_while_slices_borrow_iterate() {
    let invalid_array = "let values: [i32; 2] = [1, 2]; (&values).into_iter()";
    assert!(eval_value(invalid_array).is_err(), "{invalid_array}");
    assert!(compile(invalid_array).is_err(), "{invalid_array}");

    let valid_slice = "fn count_borrowed(values: &[i32]) -> usize { values.into_iter().count() } count_borrowed(&[1, 2])";
    assert_eq!(
        eval_value(valid_slice).unwrap(),
        Value::from(rils::value::native_usize(2))
    );
    assert_eq!(
        compile(valid_slice).unwrap().execute_value().unwrap(),
        Value::from(rils::value::native_usize(2))
    );
}

#[test]
fn removed_array_type_and_vec_mutation_are_rejected() {
    let obsolete = "let values: Array<i32> = [1, 2]; values.len()";
    assert!(eval_value(obsolete).is_err());
    assert!(compile(obsolete).is_err());

    let mutation = "let mut values: [i32; 2] = [1, 2]; values.push(3)";
    assert!(eval_value(mutation).is_err());
    assert!(compile(mutation).is_err());
}

#[test]
fn borrowed_slices_read_fixed_arrays_without_moving_them() {
    let source = r#"
        fn first(values: &[i32]) -> i32 { values[0] }
        let values: [i32; 3] = [7, 8, 9];
        first(&values) + values[1]
    "#;
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_i32(15))
    );
    let compiled = compile(source).unwrap();
    assert_eq!(
        compiled.execute_value().unwrap(),
        Value::from(rils::value::native_i32(15))
    );
    let restored = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    assert_eq!(
        restored.execute_value().unwrap(),
        Value::from(rils::value::native_i32(15))
    );
}

#[test]
fn borrowed_slices_accept_non_copy_arrays_and_vectors() {
    let source = r#"
        fn count(values: &[string]) -> usize { values.len() }
        let values: [string; 2] = ["left".to_string(), "right".to_string()];
        let mut vector: Vec<string> = Vec::new();
        vector.push("third".to_string());
        count(&values) + count(&vector) + values.len()
    "#;
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_usize(5))
    );
    assert_eq!(
        compile(source).unwrap().execute_value().unwrap(),
        Value::from(rils::value::native_usize(5))
    );
}

#[test]
fn bare_slice_types_are_rejected() {
    let source = "fn invalid(values: [i32]) {}";
    assert!(eval_value(source).is_err());
    assert!(compile(source).is_err());
}

#[test]
fn slices_cannot_return_references_to_local_arrays() {
    let source = r#"
        fn invalid() -> &[i32] {
            let values: [i32; 1] = [1];
            &values
        }
        invalid()
    "#;
    assert!(eval_value(source).is_err());
    assert!(compile(source).is_err());
}
