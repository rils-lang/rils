use rils_bytecode::{BytecodeModule, compile};
use rils_runtime::eval_value;

#[test]
fn vm_interpreter_parity_happy_paths_agree_across_all_backends() {
    let source = include_str!("fixtures/vm_interpreter_parity/parity_cases.rils");
    let interpreted =
        eval_value(source).unwrap_or_else(|err| panic!("interpreter rejected parity suite: {err}"));
    let compiled =
        compile(source).unwrap_or_else(|err| panic!("compiler rejected parity suite: {err}"));
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let stripped = BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap()).unwrap();

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded", loaded.execute_value().unwrap()),
        ("stripped", stripped.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }
}

#[test]
fn str_chars_and_bytes_enforce_rust_borrow_semantics_across_backends() {
    let cases: [(&str, &str, &[&str]); 14] = [
        (
            "return local string chars",
            "fn f() -> Iter<char> { let s = \"hi\".to_string(); s.chars() } f()",
            &["return", "local", "escape", "reference"],
        ),
        (
            "return local string bytes",
            "fn f() -> Iter<u8> { let s = \"hi\".to_string(); s.bytes() } f()",
            &["return", "local", "escape", "reference"],
        ),
        (
            "return local string via as_str().chars()",
            "fn f() -> Iter<char> { let s = \"hi\".to_string(); s.as_str().chars() } f()",
            &["return", "local", "escape", "reference"],
        ),
        (
            "return local string via as_str().trim()",
            "fn f() -> &str { let s = \" hi \".to_string(); s.as_str().trim() } f()",
            &["return", "local", "escape", "reference"],
        ),
        (
            "return local slice binding chars",
            "fn f() -> Iter<char> { let s = \"hi\".to_string(); let sl: &str = s.as_str(); sl.chars() } f()",
            &["return", "local", "escape", "reference"],
        ),
        (
            "return local string via UFCS str::chars",
            "fn f() -> Iter<char> { let s = \"hi\".to_string(); str::chars(s.as_str()) } f()",
            &["return", "local", "escape", "reference"],
        ),
        (
            "return local string via UFCS str::bytes",
            "fn f() -> Iter<u8> { let s = \"hi\".to_string(); str::bytes(s.as_str()) } f()",
            &["return", "local", "escape", "reference"],
        ),
        (
            "return local string via chars().take()",
            "fn f() -> Iter<char> { let s = \"hi\".to_string(); s.chars().take(1usize) } f()",
            &["return", "local", "escape", "reference"],
        ),
        (
            "push_str while chars iterator is live",
            "fn f() { let mut s = \"ab\".to_string(); let mut it = s.chars(); s.push_str(\"c\"); let _ = it.next(); } f()",
            &["borrowed", "borrow", "immutable"],
        ),
        (
            "push while bytes iterator is live",
            "fn f() { let mut s = \"ab\".to_string(); let mut it = s.bytes(); s.push('c'); let _ = it.next(); } f()",
            &["borrowed", "borrow", "immutable"],
        ),
        (
            "clear while chars iterator is live",
            "fn f() { let mut s = \"ab\".to_string(); let mut it = s.chars(); s.clear(); let _ = it.next(); } f()",
            &["borrowed", "borrow", "immutable"],
        ),
        (
            "move string while chars iterator is live",
            "fn f() { let s = \"ab\".to_string(); let mut it = s.chars(); let moved = s; let _ = moved; let _ = it.next(); } f()",
            &["referenced", "borrowed", "move"],
        ),
        (
            "move string while bytes iterator is live",
            "fn f() { let s = \"ab\".to_string(); let mut it = s.bytes(); let moved = s; let _ = moved; let _ = it.next(); } f()",
            &["referenced", "borrowed", "move"],
        ),
        (
            "capture local string chars iterator in nested function",
            "fn f() { let s = \"ab\".to_string(); let mut it = s.chars(); fn g() {} g(); let _ = it.next(); } f()",
            &["capture", "reference"],
        ),
    ];

    for (name, source, expected_substrings) in cases {
        let compile_err = compile(source)
            .err()
            .unwrap_or_else(|| panic!("compiler accepted {name}:\n{source}"))
            .to_string();
        let interp_err = eval_value(source)
            .expect_err(&format!("interpreter accepted {name}:\n{source}"))
            .to_string();

        for (backend, msg) in [("compiler", compile_err), ("interpreter", interp_err)] {
            let lower = msg.to_lowercase();
            assert!(
                expected_substrings
                    .iter()
                    .any(|needle| lower.contains(needle)),
                "{name} ({backend}): unexpected error `{msg}`"
            );
        }
    }
}

#[test]
fn inconsistent_break_types_in_while_and_for_are_rejected_across_backends() {
    let cases = [
        (
            "while inconsistent break types",
            "fn f(flag: bool) { while flag { if flag { break 1; } break \"two\"; } } f(true)",
        ),
        (
            "for inconsistent break types",
            "fn f() { for v in [1, 2] { if v == 1 { break 1; } break true; } } f()",
        ),
    ];

    for (name, source) in cases {
        assert!(
            compile(source).is_err(),
            "compiler unexpectedly accepted {name}:\n{source}"
        );
        assert!(
            eval_value(source).is_err(),
            "interpreter unexpectedly accepted {name}:\n{source}"
        );
    }
}
