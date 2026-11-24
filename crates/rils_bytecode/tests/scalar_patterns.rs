use rils_bytecode::{BytecodeModule, compile};
use rils_runtime::Engine;

fn assert_backends(source: &str) {
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        Engine::new().eval_value(source).unwrap(),
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{source}");
    }
}

#[test]
fn scalar_patterns_use_nested_and_inferred_types() {
    assert_backends(include_str!("fixtures/scalar_patterns/context.rils"));
}

#[test]
fn scalar_patterns_match_at_each_numeric_width() {
    for (kind, value) in [
        ("i8", "-128"),
        ("i16", "-32768"),
        ("i32", "2147483647"),
        ("i64", "4294967296"),
        ("i128", "9223372036854775808"),
        ("isize", "127"),
        ("u8", "255"),
        ("u16", "65535"),
        ("u32", "4294967295"),
        ("u64", "4294967296"),
        ("u128", "18446744073709551616"),
        ("usize", "255"),
        ("f32", "1.5"),
        ("f64", "1.5"),
    ] {
        // In an expression the minus sign calls Neg on its positive operand.
        let input = if value.starts_with('-') {
            format!("{kind}::MIN")
        } else {
            value.to_owned()
        };
        let source = format!(
            "fn hit(v: {kind}) -> bool {{ match v {{ {value} => true, _ => false }} }}
                              hit({input}) && !hit(0{kind})"
        );
        assert_backends(&source);
    }
}

#[test]
fn scalar_patterns_use_field_types_from_the_defining_file() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/scalar_patterns/project/main.rils");
    let compiled = rils_bytecode::compile_file(&path).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        Engine::new().eval_file_value(&path).unwrap(),
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn scalar_pattern_errors_are_reported_at_the_leaf_before_execution() {
    for (expression, leaf, expected) in [
        (
            "match 0u8 { 256 => (), _ => () }",
            "256",
            "outside the `u8` range",
        ),
        (
            "match 0u8 { -1 => (), _ => () }",
            "-1",
            "outside the `u8` range",
        ),
        (
            "match 0i8 { -129 => (), _ => () }",
            "-129",
            "outside the `i8` range",
        ),
        ("match 1u8 { 1i32 => (), _ => () }", "1i32", "expected `u8`"),
        (
            "match 1i32 { ON => (), _ => () }",
            "ON",
            "pattern has type `bool`",
        ),
        (
            "match 1f32 { 1.0f64 => (), _ => () }",
            "1.0f64",
            "expected `f32`",
        ),
        ("match 1i64 { 1.5 => (), _ => () }", "1.5", "expected `i64`"),
        ("match true { 1 => (), _ => () }", "1", "expected `bool`"),
        (
            "match Some(1u8) { Some(300) => (), _ => () }",
            "300",
            "outside the `u8` range",
        ),
    ] {
        let source = format!("const ON: bool = true; fn unused() {{ {expression} }}");
        let runtime = Engine::new().eval_value(&source).unwrap_err();
        let compiler = compile(&source).err().expect("invalid pattern compiled");
        for (message, span) in [
            (runtime.to_string(), runtime.span()),
            (compiler.message, compiler.span),
        ] {
            assert!(message.contains(expected), "{source}: {message}");
            assert_eq!(&source[span.start..span.end], leaf);
        }
    }
}
