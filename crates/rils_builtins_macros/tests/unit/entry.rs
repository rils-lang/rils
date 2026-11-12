use super::*;

fn attribute(name: &str, arguments: &[&str]) -> Attribute {
    Attribute {
        path: vec![name.into()],
        arguments: arguments.iter().map(|arg| vec![(*arg).into()]).collect(),
        span: Default::default(),
    }
}

#[test]
fn rejects_conflicting_or_incomplete_call_policies() {
    let mut entry = Entry::default();
    entry.attribute(&attribute("arity", &["1", "2"])).unwrap();
    assert!(entry.tokens(0, true).is_err());
    entry.attribute(&attribute("entry", &[])).unwrap();
    assert!(entry.attribute(&attribute("arity", &["1", "2"])).is_err());
    assert!(entry.tokens(1, false).is_err());
    entry.attribute(&attribute("format_args", &["2"])).unwrap();
    assert!(entry.tokens(0, true).is_err());
    for arguments in [["2", "1"], ["-1", "unbounded"], ["1", "invalid"]] {
        assert!(
            Entry::default()
                .attribute(&attribute("arity", &arguments))
                .is_err()
        );
    }
}

#[test]
fn accepts_optional_format_string_and_fixed_context_entries() {
    let mut entry = Entry::default();
    entry.attribute(&attribute("entry", &[])).unwrap();
    assert!(entry.tokens(1, false).is_ok());
    entry
        .attribute(&attribute("arity", &["0", "unbounded"]))
        .unwrap();
    entry.attribute(&attribute("format_args", &["0"])).unwrap();
    entry
        .attribute(&attribute("native_macro", &["emit"]))
        .unwrap();
    assert!(entry.tokens(0, true).is_ok());
}
