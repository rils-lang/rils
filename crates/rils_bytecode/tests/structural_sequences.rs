use rils_bytecode::{BytecodeModule, compile};

#[test]
fn structural_sequences_keep_layout_and_ownership_across_backends() {
    let source = include_str!("fixtures/structural_sequences/members.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn structural_sequences_reject_growth_unsized_values_and_borrowed_consumption() {
    for source in [
        include_str!("fixtures/structural_sequences/array_mutation.rils"),
        include_str!("fixtures/structural_sequences/slice_owned.rils"),
        include_str!("fixtures/structural_sequences/borrowed_array_consumption.rils"),
        include_str!("fixtures/structural_sequences/borrowed_array_method_value.rils"),
    ] {
        assert!(rils_runtime::eval_value(source).is_err(), "{source}");
        assert!(compile(source).is_err(), "{source}");
    }

    let slice_iter = include_str!("fixtures/structural_sequences/slice_consumption.rils");
    let interpreted = rils_runtime::eval_value(slice_iter).unwrap();
    let compiled = compile(slice_iter).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<usize>(), Ok(2usize));
    }
}
