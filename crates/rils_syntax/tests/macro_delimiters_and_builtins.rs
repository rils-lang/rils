use rils_syntax::{
    lex,
    macros::{BuiltinMacroKind, NativeMacroDefinition},
    parser::parse_with_native_macros,
};

const BUILTIN_MACROS: &[NativeMacroDefinition] = &[
    NativeMacroDefinition {
        name: "assert",
        target: "#rils_native_assert",
        kind: BuiltinMacroKind::Forward,
        min_arity: 1,
        max_arity: 2,
        format: None,
    },
    NativeMacroDefinition {
        name: "assert_eq",
        target: "",
        kind: BuiltinMacroKind::AssertEq,
        min_arity: 2,
        max_arity: usize::MAX,
        format: None,
    },
    NativeMacroDefinition {
        name: "assert_ne",
        target: "",
        kind: BuiltinMacroKind::AssertNe,
        min_arity: 2,
        max_arity: usize::MAX,
        format: None,
    },
    NativeMacroDefinition {
        name: "format",
        target: "#rils_native_format",
        kind: BuiltinMacroKind::Forward,
        min_arity: 1,
        max_arity: usize::MAX,
        format: Some(0),
    },
    NativeMacroDefinition {
        name: "matches",
        target: "",
        kind: BuiltinMacroKind::Matches,
        min_arity: 2,
        max_arity: 2,
        format: None,
    },
    NativeMacroDefinition {
        name: "println",
        target: "#rils_native_println",
        kind: BuiltinMacroKind::Forward,
        min_arity: 0,
        max_arity: usize::MAX,
        format: Some(0),
    },
    NativeMacroDefinition {
        name: "vec",
        target: "",
        kind: BuiltinMacroKind::Vec,
        min_arity: 0,
        max_arity: usize::MAX,
        format: None,
    },
];

#[test]
fn parses_macro_delimiters_and_builtin_macros_and_records_all_references() {
    let source = include_str!("fixtures/macro_delimiters_and_builtins.rils");
    let program = parse_with_native_macros(lex(source).unwrap(), BUILTIN_MACROS).unwrap();

    let count = |name: &str| {
        program
            .macros
            .iter()
            .find(|symbol| symbol.name == name)
            .map(|symbol| symbol.references.len())
            .unwrap_or(0)
    };

    assert_eq!(count("wrap_paren"), 4);
    assert_eq!(count("wrap_bracket"), 3);
    assert_eq!(count("wrap_brace"), 1);
    assert_eq!(count("vec"), 6);
    assert_eq!(count("matches"), 3);
    assert_eq!(count("assert_eq"), 4);
    assert_eq!(count("assert_ne"), 2);
    assert_eq!(count("println"), 2);
}

#[test]
fn rejects_invalid_builtin_macro_and_delimiter_forms() {
    let cases = [
        ("vec lone comma", "let v = vec![,];"),
        ("vec empty element", "let v = vec![1, , 2];"),
        ("vec missing repeat value", "let v = vec![; 3];"),
        ("vec missing repeat count", "let v = vec![1;];"),
        ("vec extra semicolon", "let v = vec![1; 2; 3];"),
        ("vec comma before semicolon", "let v = vec![1, 2; 3];"),
        ("vec comma after semicolon", "let v = vec![1; 2, 3];"),
        ("matches empty", "let b = matches!();"),
        ("matches missing pattern", "let b = matches!(1);"),
        ("matches trailing comma only", "let b = matches!(1,);"),
        ("matches extra argument", "let b = matches!(1, 1, 2);"),
        (
            "matches empty pattern before if",
            "let b = matches!(1, if true);",
        ),
        ("matches empty guard after if", "let b = matches!(1, x if);"),
        ("assert_eq empty", "assert_eq!();"),
        ("assert_eq one arg", "assert_eq!(1);"),
        ("assert_eq one arg trailing comma", "assert_eq!(1,);"),
        ("assert_eq empty first arg", "assert_eq!(, 1);"),
        ("assert_eq non-string format", "assert_eq!(1, 2, 42);"),
        (
            "assert_eq missing format value",
            "assert_eq!(1, 2, \"{}\");",
        ),
        (
            "assert_eq unused format value",
            "assert_eq!(1, 2, \"plain\", 3);",
        ),
        ("assert_ne empty", "assert_ne!();"),
        ("assert_ne one arg", "assert_ne!(1);"),
        (
            "assert_ne missing format value",
            "assert_ne!(1, 2, \"{}\");",
        ),
        ("shadow builtin macro vec", "macro vec { () => { 0 } }"),
        (
            "shadow builtin macro matches",
            "macro matches { () => { false } }",
        ),
        (
            "macro inside brackets",
            "let a = [macro bad { () => { 1 } }];",
        ),
    ];

    for (label, source) in cases {
        let tokens = lex(source).unwrap();
        let error = parse_with_native_macros(tokens, BUILTIN_MACROS)
            .expect_err(&format!("case `{label}` should fail to parse: {source}"));
        assert!(!error.message.is_empty(), "{label}");
    }
}
