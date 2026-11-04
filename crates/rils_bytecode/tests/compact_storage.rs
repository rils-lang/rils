use rils_bytecode::{BytecodeModule, compile};

#[test]
fn compact_storage_transfers_and_lexical_writes_match_all_backends() {
    let source = include_str!("fixtures/compact_storage/transfers.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for result in [
        Ok(interpreted),
        module.execute_value(),
        loaded.execute_value(),
    ] {
        assert_eq!(result.unwrap().get_cloned::<i32>(), Ok(42));
    }
}
