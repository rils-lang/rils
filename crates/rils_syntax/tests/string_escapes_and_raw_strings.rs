use rils_syntax::{
    lex,
    macros::{BuiltinMacroKind, NativeMacroDefinition},
    parser::parse_with_native_macros,
    token::TokenKind,
};

const FORMAT_MACRO: &[NativeMacroDefinition] = &[NativeMacroDefinition {
    name: "format",
    target: "#rils_native_format",
    kind: BuiltinMacroKind::Forward,
    min_arity: 1,
    max_arity: usize::MAX,
    format: Some(0),
}];

fn lex_single_string(source: &str) -> String {
    let tokens = lex(source).unwrap_or_else(|error| panic!("failed to lex `{source}`: {error:?}"));
    assert_eq!(
        tokens.len(),
        1,
        "expected single token for `{source}`: {tokens:?}"
    );
    match &tokens[0].kind {
        TokenKind::String(value) => value.clone(),
        other => panic!("expected string token for `{source}`, got {other:?}"),
    }
}

fn lex_single_char(source: &str) -> char {
    let tokens = lex(source).unwrap_or_else(|error| panic!("failed to lex `{source}`: {error:?}"));
    assert_eq!(
        tokens.len(),
        1,
        "expected single token for `{source}`: {tokens:?}"
    );
    match tokens[0].kind {
        TokenKind::Char(value) => value,
        ref other => panic!("expected char token for `{source}`, got {other:?}"),
    }
}

#[test]
fn parses_fixture_with_escapes_continuations_and_raw_strings() {
    let source = include_str!("fixtures/string_escapes_and_raw_strings.rils");
    let tokens = lex(source).expect("fixture must lex cleanly");
    parse_with_native_macros(tokens, FORMAT_MACRO).expect("fixture must parse cleanly");
}

#[test]
fn lexes_string_and_char_escape_matrix() {
    let string_cases = [
        (r#""\0""#, "\0"),
        (r#""\00""#, "\0"),
        (r#""\000""#, "\0"),
        (r#""\07""#, "\x07"),
        (r#""\33""#, "\x1b"),
        (r#""\033""#, "\x1b"),
        (r#""\033[91mred\033[0m""#, "\x1b[91mred\x1b[0m"),
        (r#""\0330""#, "\x1b0"),
        (r#""\08""#, "\08"),
        (r#""\101\177""#, "A\x7f"),
        (r#""\'""#, "'"),
        (r#""'""#, "'"),
        (r#""\"""#, "\""),
        (r#""\\""#, "\\"),
        (r#""\n\r\t""#, "\n\r\t"),
        (r#""\x00\x41\x7f\x7F""#, "\0A\x7f\x7f"),
        (
            r#""\u{0}\u{41}\u{000041}\u{4E2D}\u{1F600}\u{1_F_600_}""#,
            "\0AA中😀😀",
        ),
        (
            r#""\u{D7FF}\u{E000}\u{10FFFF}""#,
            "\u{D7FF}\u{E000}\u{10FFFF}",
        ),
        ("\"hello \\\n    world\"", "hello world"),
        ("\"hello \\\n\t  \n  world\"", "hello world"),
        ("\"hello \\\r\n    world\"", "hello world"),
        ("\"hello \\\r\n\r\n\t world\"", "hello world"),
        ("\"line1\r\nline2\"", "line1\nline2"),
    ];
    for (source, expected) in string_cases {
        assert_eq!(lex_single_string(source), expected, "source: {source:?}");
    }

    let char_cases = [
        (r#"'\0'"#, '\0'),
        (r#"'\00'"#, '\0'),
        (r#"'\000'"#, '\0'),
        (r#"'\07'"#, '\x07'),
        (r#"'\33'"#, '\x1b'),
        (r#"'\033'"#, '\x1b'),
        (r#"'\101'"#, 'A'),
        (r#"'\177'"#, '\x7f'),
        (r#"'"'"#, '"'),
        (r#"'\"'"#, '"'),
        (r#"'\''"#, '\''),
        (r#"'\\'"#, '\\'),
        (r#"'\n'"#, '\n'),
        (r#"'\r'"#, '\r'),
        (r#"'\t'"#, '\t'),
        (r#"'\x00'"#, '\0'),
        (r#"'\x41'"#, 'A'),
        (r#"'\x7f'"#, '\x7f'),
        (r#"'\x7F'"#, '\x7f'),
        (r#"'\u{0}'"#, '\0'),
        (r#"'\u{41}'"#, 'A'),
        (r#"'\u{000041}'"#, 'A'),
        (r#"'\u{D7FF}'"#, '\u{D7FF}'),
        (r#"'\u{E000}'"#, '\u{E000}'),
        (r#"'\u{4E2D}'"#, '中'),
        (r#"'\u{1_F600}'"#, '😀'),
        (r#"'\u{10FFFF}'"#, '\u{10FFFF}'),
    ];
    for (source, expected) in char_cases {
        assert_eq!(lex_single_char(source), expected, "source: {source:?}");
    }
}

#[test]
fn lexes_raw_strings_and_preserves_r_identifiers() {
    let raw_cases = [
        (r#"r"""#, ""),
        (r##"r#""#"##, ""),
        (r#"r"a\nb\0\x41\u{41}""#, r"a\nb\0\x41\u{41}"),
        (r#"r"trailing\""#, r"trailing\"),
        (
            r##"r#"contains "quotes" and \"#"##,
            r#"contains "quotes" and \"#,
        ),
        (r###"r##"inner "# and ""##"###, "inner \"# and \""),
        ("r\"line1\r\nline2\"", "line1\nline2"),
        ("r#\"a\r\nb\"#", "a\nb"),
        ("r\"a \\\n    b\"", "a \\\n    b"),
    ];
    for (source, expected) in raw_cases {
        assert_eq!(lex_single_string(source), expected, "source: {source:?}");
    }

    // Raw string with maximum allowed 255 `#` delimiters succeeds.
    let hashes = "#".repeat(255);
    let max_raw = format!("r{hashes}\"ok\"{hashes}");
    assert_eq!(lex_single_string(&max_raw), "ok");

    // Trailing `#` beyond the raw string's delimiter count remains a separate `#` token.
    let extra_hash = lex(r###"r#"ok"##"###).expect("extra trailing `#` stays separate token");
    assert_eq!(extra_hash.len(), 2);
    assert_eq!(extra_hash[0].kind, TokenKind::String("ok".into()));
    assert_eq!(extra_hash[1].kind, TokenKind::Hash);

    // Identifiers `r`, `return`, `r_name`, and `r#ident` are not misclassified as raw strings.
    let tokens = lex("let r = return; r + r_name + r#ident").expect("identifiers must lex");
    assert!(matches!(tokens[1].kind, TokenKind::Identifier(ref name) if name == "r"));
    assert!(matches!(tokens[3].kind, TokenKind::Return));
    assert!(matches!(tokens[5].kind, TokenKind::Identifier(ref name) if name == "r"));
    assert!(matches!(tokens[7].kind, TokenKind::Identifier(ref name) if name == "r_name"));
    assert!(matches!(tokens[9].kind, TokenKind::Identifier(ref name) if name == "r"));
    assert!(matches!(tokens[10].kind, TokenKind::Hash));
    assert!(matches!(tokens[11].kind, TokenKind::Identifier(ref name) if name == "ident"));
}

#[test]
fn rejects_invalid_escapes_chars_and_raw_strings_with_precise_spans() {
    let cases = [
        ("short hex in string (empty)", r#""\x""#, "too short", r"\x"),
        (
            "short hex in string (1 digit)",
            r#""\x4""#,
            "too short",
            r"\x4",
        ),
        ("short hex in char (empty)", r#"'\x'"#, "too short", r"\x"),
        (
            "short hex in char (1 digit)",
            r#"'\x4'"#,
            "too short",
            r"\x4",
        ),
        (
            "invalid hex digit in string",
            r#""\x4g""#,
            "invalid character in numeric escape",
            r"\x4g",
        ),
        (
            "invalid hex digit in char",
            r#"'\xg0'"#,
            "invalid character in numeric escape",
            r"\xg",
        ),
        (
            "hex escape > 0x7F in string",
            r#""a\x80b""#,
            "out of range hex escape",
            r"\x80",
        ),
        (
            "hex escape 0xFF in string",
            r#""\xFF""#,
            "out of range hex escape",
            r"\xFF",
        ),
        (
            "hex escape > 0x7F in char",
            r#"'\x80'"#,
            "out of range hex escape",
            r"\x80",
        ),
        (
            "unicode missing open brace in string",
            r#""\u41""#,
            "expected `{`",
            r"\u",
        ),
        (
            "unicode missing open brace in char",
            r#"'\u41'"#,
            "expected `{`",
            r"\u",
        ),
        (
            "empty unicode escape in string",
            r#""\u{}""#,
            "empty unicode escape",
            r"\u{}",
        ),
        (
            "empty unicode escape in char",
            r#"'\u{}'"#,
            "empty unicode escape",
            r"\u{}",
        ),
        (
            "unicode leading underscore in string",
            r#""\u{_41}""#,
            "must start with a hex digit",
            r"\u{_",
        ),
        (
            "unicode leading underscore in char",
            r#"'\u{_0}'"#,
            "must start with a hex digit",
            r"\u{_",
        ),
        (
            "overlong unicode escape (7 digits)",
            r#""\u{0000041}""#,
            "overlong unicode escape",
            r"\u{0000041}",
        ),
        (
            "overlong unicode escape (non-zero)",
            r#""\u{1234567}""#,
            "overlong unicode escape",
            r"\u{1234567}",
        ),
        (
            "unicode surrogate lower bound",
            r#""a\u{D800}b""#,
            "surrogate",
            r"\u{D800}",
        ),
        (
            "unicode surrogate upper bound",
            r#"'\u{DFFF}'"#,
            "surrogate",
            r"\u{DFFF}",
        ),
        (
            "unicode above max scalar",
            r#""\u{110000}""#,
            "10FFFF",
            r"\u{110000}",
        ),
        (
            "unicode 0xFFFFFF",
            r#"'\u{FFFFFF}'"#,
            "10FFFF",
            r"\u{FFFFFF}",
        ),
        (
            "unterminated unicode before quote",
            r#""\u{41""#,
            "unterminated unicode escape",
            r"\u{41",
        ),
        (
            "unterminated unicode before EOF",
            r#""\u{41"#,
            "unterminated unicode escape",
            r"\u{41",
        ),
        (
            "invalid char in unicode escape",
            r#""\u{4g}""#,
            "invalid character in unicode escape",
            r"\u{4g",
        ),
        (
            "octal escape > 0o177 in string",
            r#""a\200b""#,
            "out of range octal escape",
            r"\200",
        ),
        (
            "octal escape 0o377 in string",
            r#""\377""#,
            "out of range octal escape",
            r"\377",
        ),
        (
            "octal escape > 0o177 in char",
            r#"'\200'"#,
            "out of range octal escape",
            r"\200",
        ),
        (
            "non-octal digit 8 after backslash in string",
            r#""\8""#,
            "unsupported escape sequence",
            r"\8",
        ),
        (
            "non-octal digit 9 after backslash in char",
            r#"'\9'"#,
            "unsupported escape sequence",
            r"\9",
        ),
        (
            "unsupported escape in string",
            r#""\q""#,
            "unsupported escape sequence",
            r"\q",
        ),
        (
            "unsupported escape in char",
            r#"'\q'"#,
            "unsupported escape sequence",
            r"\q",
        ),
        (
            "trailing space before newline is not continuation",
            "\"a\\ \nb\"",
            "unsupported escape sequence",
            "\\ ",
        ),
        (
            "line continuation forbidden in char (LF)",
            "'\\\n'",
            "line continuation escape",
            "\\\n",
        ),
        (
            "line continuation forbidden in char (CRLF)",
            "'\\\r\n'",
            "line continuation escape",
            "\\\r\n",
        ),
        ("empty char literal", "''", "empty character literal", "''"),
        ("multi-char literal", "'ab'", "exactly one character", "'ab"),
        (
            "unterminated char at EOF",
            "'a",
            "unterminated character literal",
            "'a",
        ),
        (
            "unterminated char at newline",
            "'a\n'",
            "unterminated character literal",
            "'a\n",
        ),
        (
            "unterminated raw string",
            r#"r"hello"#,
            "unterminated raw string",
            r#"r"hello"#,
        ),
        (
            "unterminated hashed raw string",
            r##"r#"hello""##,
            "unterminated raw string",
            r##"r#"hello""##,
        ),
        (
            "raw string with too few closing hashes",
            r####"r###"hello"##"####,
            "unterminated raw string",
            r####"r###"hello"##"####,
        ),
    ];

    for (label, source, expected_message, expected_slice) in cases {
        let error = lex(source).expect_err(&format!("case `{label}` must fail: {source:?}"));
        assert!(
            error.message.contains(expected_message),
            "case `{label}` expected error containing `{expected_message}`, got `{}`",
            error.message
        );
        assert_eq!(
            &source[error.span.start..error.span.end],
            expected_slice,
            "case `{label}` unexpected error span for `{source:?}`"
        );
    }

    // Raw string with 256 `#` delimiters exceeds the 255 cap.
    let too_many = "#".repeat(256);
    let source = format!("r{too_many}\"hi\"{too_many}");
    let error = lex(&source).expect_err("256 hashes must fail");
    assert!(
        error.message.contains("255"),
        "expected 255 hash limit error, got `{}`",
        error.message
    );
}
