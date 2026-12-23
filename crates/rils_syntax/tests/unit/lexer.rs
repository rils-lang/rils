use super::*;

#[test]
fn scans_keywords_numbers_and_comments() {
    let tokens = lex("let mut answer = 40 + 2.5; // ok").unwrap();
    assert!(matches!(tokens[0].kind, TokenKind::Let));
    assert!(matches!(tokens[1].kind, TokenKind::Mut));
    assert!(matches!(tokens[2].kind, TokenKind::Identifier(_)));
    assert!(matches!(tokens[4].kind, TokenKind::Integer(40)));
    assert!(matches!(tokens[6].kind, TokenKind::Float(value) if value == 2.5));
}

#[test]
fn scans_multi_character_arrows_and_comparisons() {
    let tokens = lex("-> <= => >= == !=").unwrap();
    assert!(matches!(tokens[0].kind, TokenKind::Arrow));
    assert!(matches!(tokens[1].kind, TokenKind::LessEqual));
    assert!(matches!(tokens[2].kind, TokenKind::FatArrow));
    assert!(matches!(tokens[3].kind, TokenKind::GreaterEqual));
    assert!(matches!(tokens[4].kind, TokenKind::EqualEqual));
    assert!(matches!(tokens[5].kind, TokenKind::BangEqual));
}

#[test]
fn scans_macro_keyword_and_metavariables() {
    let tokens = lex("macro twice($value) { $value + $value }").unwrap();
    assert!(matches!(tokens[0].kind, TokenKind::Macro));
    assert!(matches!(tokens[3].kind, TokenKind::Dollar));
    assert!(matches!(tokens[4].kind, TokenKind::Identifier(_)));
}

#[test]
fn scans_binary_octal_hex_and_underscore_numeric_literals() {
    let cases = [
        ("0b0", TokenKind::Integer(0)),
        ("0B1010_0101", TokenKind::Integer(0b1010_0101)),
        ("0b1010_0101u8", TokenKind::U8(0b1010_0101)),
        ("0b_1111_0000_u16", TokenKind::U16(0b1111_0000)),
        (
            "0b1000_0000i8",
            TokenKind::SignedMinMagnitude(Some(crate::types::IntegerType::I8)),
        ),
        ("0o0", TokenKind::Integer(0)),
        ("0o33", TokenKind::Integer(0o33)),
        ("0O755", TokenKind::Integer(0o755)),
        ("0o755_u32", TokenKind::U32(0o755)),
        (
            "0o200i8",
            TokenKind::SignedMinMagnitude(Some(crate::types::IntegerType::I8)),
        ),
        ("0x0", TokenKind::Integer(0)),
        ("0x1b", TokenKind::Integer(0x1b)),
        ("0XFF_u8", TokenKind::U8(0xFF)),
        ("0xdead_beef_u32", TokenKind::U32(0xdead_beef)),
        ("0x10f32", TokenKind::Integer(0x10f32)),
        (
            "0x80i8",
            TokenKind::SignedMinMagnitude(Some(crate::types::IntegerType::I8)),
        ),
        (
            "0x8000_0000_0000_0000_0000_0000_0000_0000",
            TokenKind::SignedMinMagnitude(None),
        ),
        (
            "0xFFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFFu128",
            TokenKind::U128(u128::MAX),
        ),
        ("1_000_000", TokenKind::Integer(1_000_000)),
        ("1_000_i64", TokenKind::I64(1_000)),
        ("1_000.25_5", TokenKind::Float(1000.255)),
        ("1_000.5_f32", TokenKind::F32(1000.5)),
    ];
    for (source, expected) in cases {
        let tokens = lex(source).unwrap_or_else(|err| panic!("failed to lex `{source}`: {err:?}"));
        assert_eq!(tokens.len(), 1, "expected 1 token for `{source}`");
        assert_eq!(tokens[0].kind, expected, "source: `{source}`");
    }

    for (source, expected_error) in [
        ("0b", "no valid digits found for binary literal"),
        ("0b_", "no valid digits found for binary literal"),
        ("0b2", "invalid digit `2` in binary literal"),
        ("0b102", "invalid digit `2` in binary literal"),
        ("0o", "no valid digits found for octal literal"),
        ("0o_", "no valid digits found for octal literal"),
        ("0o8", "invalid digit `8` in octal literal"),
        ("0o78", "invalid digit `8` in octal literal"),
        ("0x", "no valid digits found for hexadecimal literal"),
        ("0x_", "no valid digits found for hexadecimal literal"),
        ("0x10g", "invalid numeric literal suffix `g`"),
        ("0o10.5", "octal float literals are not supported"),
        ("0o10f32", "octal float literals are not supported"),
        ("0x10.5", "hexadecimal float literals are not supported"),
        ("0b10.5", "binary float literals are not supported"),
    ] {
        let err = lex(source).expect_err(&format!("expected lex error for `{source}`"));
        assert!(
            err.message.contains(expected_error),
            "source `{source}` expected `{expected_error}`, got `{}`",
            err.message
        );
    }
}
