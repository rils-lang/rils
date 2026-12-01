use rils_runtime::eval_value;

#[test]
fn formatting_trait_signatures_resolve_declared_aliases() {
    let fixture = include_str!("fixtures/formatter_signature_identity.rils");
    for (formatter, error) in [
        ("Output", "Error"),
        ("Formatter", "FormatError"),
        ("core::fmt::Formatter", "core::fmt::FormatError"),
    ] {
        let source = fixture
            .replace("&mut Output", &format!("&mut {formatter}"))
            .replace("Result<(), Error>", &format!("Result<(), {error}>"));
        let result = eval_value(&source).unwrap_or_else(|error| panic!("{source}: {error}"));
        assert_eq!(result.get_cloned::<i32>().unwrap(), 7);
    }
}

#[test]
fn distinct_user_types_do_not_match_formatting_trait_signatures() {
    let fixture = include_str!("fixtures/formatter_signature_identity.rils");
    for (old, new) in [
        ("&mut Output", "&mut other::Formatter"),
        ("Result<(), Error>", "Result<(), other::Formatter>"),
    ] {
        // Keep the body valid for both receiver types so the diagnostic tests the trait signature.
        let source = fixture
            .replace("formatter.write_str(\"label\")", "Ok(())")
            .replace(old, new);
        let error = eval_value(&source).expect_err("different declarations must not match");
        assert!(
            error.to_string().contains("does not match"),
            "{source}: {error}"
        );
    }
}
