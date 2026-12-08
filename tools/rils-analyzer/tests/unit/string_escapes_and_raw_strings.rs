use super::{HostContract, completion_named, diagnostics, json, position, test_server};

#[test]
fn analyzer_handles_escapes_raw_strings_diagnostics_and_completion_recovery() {
    // 1. Valid fixture analyzes cleanly without diagnostics.
    let text = include_str!("../fixtures/string_escapes_and_raw_strings.rils");
    let uri = "file:///string-escapes-and-raw-strings.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    let analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );

    // 2. Member completion recovery keeps working after raw strings containing
    // unbalanced `{`, quotes, and trailing `\`.
    let recovery_source = r##"
fn f() {
    let raw_quote = r#"a "{" b"#;
    let raw_slash = r"trail\";
    raw_quote.
}
"##;
    let recovery_uri = "file:///raw-string-recovery.rils".to_owned();
    let recovery_server = test_server(&recovery_uri, recovery_source, HostContract::new());
    let dot_after = recovery_source.find("raw_quote.").unwrap() + "raw_quote.".len();
    let [line, character] = position(recovery_source, dot_after);
    let items = recovery_server
        .completion(&json!({
            "textDocument": {"uri": recovery_uri},
            "position": {"line": line, "character": character}
        }))
        .unwrap();
    let arr = items.as_array().unwrap();
    assert!(
        arr.iter().any(|item| completion_named(item, "len")),
        "expected `&str` member `len` completion after raw strings, got {items}"
    );
    assert!(
        arr.iter().any(|item| completion_named(item, "contains")),
        "expected `&str` member `contains` completion after raw strings, got {items}"
    );

    // 3. Invalid escape lex diagnostics point precisely at the offending escape sequence.
    let invalid_source = "fn bad() {\n    let s = \"prefix\\u{D800}suffix\";\n}\n";
    let invalid_uri = "file:///invalid-escape.rils".to_owned();
    let invalid_server = test_server(&invalid_uri, invalid_source, HostContract::new());
    let published = diagnostics(
        invalid_source,
        &invalid_server.documents[&invalid_uri].analysis,
    );
    assert_eq!(published.len(), 1, "expected 1 diagnostic: {published:?}");
    let message = published[0]["message"].as_str().unwrap_or("");
    assert!(
        message.contains("surrogate"),
        "expected surrogate diagnostic, got `{message}`"
    );
    let escape_start = invalid_source.find("\\u{D800}").unwrap();
    let escape_end = escape_start + "\\u{D800}".len();
    let [start_line, start_char] = position(invalid_source, escape_start);
    let [end_line, end_char] = position(invalid_source, escape_end);
    assert_eq!(published[0]["range"]["start"]["line"], start_line);
    assert_eq!(published[0]["range"]["start"]["character"], start_char);
    assert_eq!(published[0]["range"]["end"]["line"], end_line);
    assert_eq!(published[0]["range"]["end"]["character"], end_char);
}
