use std::hash::Hasher as RustHasher;

use rils_bytecode::{BYTECODE_FORMAT_VERSION, BytecodeModule, PruneOptions, compile};

#[test]
fn default_hasher_methods_match_rust_std_across_interpreter_vm_and_reloaded_bytecode() {
    let mut expected = std::collections::hash_map::DefaultHasher::new();
    expected.write_u8(127u8);
    expected.write_u16(4660u16);
    expected.write_u32(3_735_928_559u32);
    expected.write_u64(81_985_529_216_486_895u64);
    expected.write_u128(u128::MAX);
    expected.write_usize(42usize);
    expected.write_i8(i8::MIN);
    expected.write_i16(-12345i16);
    expected.write_i32(i32::MIN);
    expected.write_i64(i64::MIN);
    expected.write_i128(i128::MIN);
    expected.write_isize(-99isize);
    expected.write_usize(3usize); // write_length_prefix(3)
    expected.write(b"");
    expected.write_u8(0xff); // write_str("")
    expected.write("hello 世界".as_bytes());
    expected.write_u8(0xff); // write_str("hello 世界")
    expected.write(b"rils");
    expected.write_u8(0xff); // write_str(&owned)
    expected.write_u64(999u64);
    expected.write_i32(-555i32);
    expected.write(b"tail");
    expected.write_u8(0xff);
    expected.write_u32(77u32);
    expected.write_i16(-321i16);
    expected.write_usize(9usize);
    expected.write(b"rils");
    expected.write_u8(0xff);
    let expected_digest = expected.finish();

    let source = include_str!("fixtures/hasher_methods/default_hasher_methods.rils");
    let interpreted = rils_runtime::eval_value(source).expect("interpreter failed");
    let compiled = compile(source).expect("compiler failed");
    assert_eq!(BYTECODE_FORMAT_VERSION, 9);
    let bytes = compiled.to_bytes().expect("encode failed");
    let loaded = BytecodeModule::from_bytes(&bytes).expect("decode failed");

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().expect("vm failed")),
        ("loaded vm", loaded.execute_value().expect("loaded failed")),
    ] {
        assert_eq!(
            value.get_cloned::<u64>(),
            Ok(expected_digest),
            "default_hasher_methods ({backend}) digest mismatch"
        );
    }
}

#[test]
fn custom_hasher_defaults_and_overrides_agree_across_backends_and_pruning() {
    let source = include_str!("fixtures/hasher_methods/custom_hasher_defaults_and_overrides.rils");
    let interpreted = rils_runtime::eval_value(source).expect("interpreter failed");
    let compiled = compile(source).expect("compiler failed");
    let bytes = compiled.to_bytes().expect("encode failed");
    let loaded = BytecodeModule::from_bytes(&bytes).expect("decode failed");
    let pruned = compiled
        .prune(&PruneOptions::executable())
        .expect("prune failed");
    let pruned_loaded =
        BytecodeModule::from_bytes(&pruned.to_bytes().expect("pruned encode failed"))
            .expect("pruned decode failed");

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().expect("vm failed")),
        ("loaded vm", loaded.execute_value().expect("loaded failed")),
        (
            "pruned vm",
            pruned_loaded.execute_value().expect("pruned failed"),
        ),
    ] {
        assert_eq!(
            value.get_cloned::<bool>(),
            Ok(true),
            "custom_hasher_defaults_and_overrides ({backend}) returned {value:?}"
        );
    }
}
