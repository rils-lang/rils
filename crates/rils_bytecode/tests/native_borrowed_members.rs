use rils_bytecode::{BytecodeModule, compile};

#[test]
fn methods_on_borrowed_map_entries_match_across_backends() {
    for (source, expected) in [
        (
            include_str!("fixtures/native_records/borrowed_map_entry_method.rils"),
            42,
        ),
        (
            include_str!("fixtures/native_records/borrowed_map_entry_matrix.rils"),
            84,
        ),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap();
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<i32>(), Ok(expected));
        }
    }
}

#[test]
fn derived_clone_on_borrowed_map_entry_produces_an_owned_value() {
    let source = include_str!("fixtures/native_records/borrowed_map_entry_clone.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(42));
    }
}
