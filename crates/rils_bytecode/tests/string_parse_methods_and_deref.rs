use rils_bytecode::{BytecodeModule, compile};

fn assert_all_backends_true(label: &str, source: &str) {
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("{label} interpreter failed: {error}"));
    let compiled =
        compile(source).unwrap_or_else(|error| panic!("{label} compiler failed: {error}"));
    let bytes = compiled
        .to_bytes()
        .unwrap_or_else(|error| panic!("{label} encode failed: {error}"));
    let loaded = BytecodeModule::from_bytes(&bytes)
        .unwrap_or_else(|error| panic!("{label} decode failed: {error}"));
    for (backend, value) in [
        ("interpreter", interpreted),
        (
            "vm",
            compiled
                .execute_value()
                .unwrap_or_else(|error| panic!("{label} vm failed: {error}")),
        ),
        (
            "loaded vm",
            loaded
                .execute_value()
                .unwrap_or_else(|error| panic!("{label} loaded vm failed: {error}")),
        ),
    ] {
        assert_eq!(
            value.get_cloned::<bool>(),
            Ok(true),
            "{label} ({backend}) returned {value:?}"
        );
    }
}

#[test]
fn string_parse_methods_and_deref_agree_across_interpreter_vm_and_reloaded_bytecode() {
    for (label, source) in [
        (
            "parse_and_from_str",
            include_str!("fixtures/string_parse_methods_and_deref/parse_and_from_str.rils"),
        ),
        (
            "str_methods_and_bytes",
            include_str!("fixtures/string_parse_methods_and_deref/str_methods_and_bytes.rils"),
        ),
        (
            "string_mut_and_deref",
            include_str!("fixtures/string_parse_methods_and_deref/string_mut_and_deref.rils"),
        ),
    ] {
        assert_all_backends_true(label, source);
    }
}

#[test]
fn string_mutation_boundary_errors_agree_across_backends() {
    let cases = [
        (
            "truncate non-char-boundary inline",
            r#"let mut s = string::from("aé"); s.truncate(2usize); true"#,
            "char boundary",
        ),
        (
            "truncate non-char-boundary heap",
            r#"let mut s = string::from("012345678901234567890123é"); s.truncate(25usize); true"#,
            "char boundary",
        ),
        (
            "insert out of bounds",
            r#"let mut s = string::from("abc"); s.insert(4usize, 'x'); true"#,
            "out of bounds",
        ),
        (
            "insert non-char-boundary",
            r#"let mut s = string::from("中"); s.insert(1usize, 'x'); true"#,
            "char boundary",
        ),
        (
            "insert_str out of bounds",
            r#"let mut s = string::from("abc"); s.insert_str(5usize, "xy"); true"#,
            "out of bounds",
        ),
        (
            "insert_str non-char-boundary",
            r#"let mut s = string::from("a中"); s.insert_str(2usize, "xy"); true"#,
            "char boundary",
        ),
        (
            "remove out of bounds",
            r#"let mut s = string::from("abc"); let _ = s.remove(3usize); true"#,
            "out of bounds",
        ),
        (
            "remove non-char-boundary",
            r#"let mut s = string::from("aé"); let _ = s.remove(2usize); true"#,
            "char boundary",
        ),
        (
            "split_off out of bounds",
            r#"let mut s = string::from("abc"); let _ = s.split_off(4usize); true"#,
            "out of bounds",
        ),
        (
            "split_off non-char-boundary",
            r#"let mut s = string::from("a中"); let _ = s.split_off(2usize); true"#,
            "char boundary",
        ),
    ];
    for (label, source, expected) in cases {
        let interp_err = rils_runtime::eval_value(source)
            .expect_err(&format!("{label}: interpreter must fail"))
            .to_string();
        let compiled = compile(source).unwrap();
        let bytes = compiled.to_bytes().unwrap();
        let loaded = BytecodeModule::from_bytes(&bytes).unwrap();
        let vm_err = compiled
            .execute_value()
            .expect_err(&format!("{label}: vm must fail"))
            .to_string();
        let loaded_err = loaded
            .execute_value()
            .expect_err(&format!("{label}: loaded vm must fail"))
            .to_string();
        for (backend, actual) in [
            ("interpreter", interp_err),
            ("vm", vm_err),
            ("loaded vm", loaded_err),
        ] {
            assert!(
                actual.to_lowercase().contains(expected),
                "[{label}] {backend}: expected `{expected}`, got `{actual}`"
            );
        }
    }
}
