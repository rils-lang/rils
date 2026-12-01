use super::*;

const SOURCE: &str = include_str!("../fixtures/native_instances.rs");
fn definition(source: &str) -> syn::Result<Definition> {
    Definition::parse(
        syn::parse_quote!(core::fixture::accumulator),
        syn::parse_str(source)?,
    )
}

#[test]
fn finite_mapping_generates_exact_instances_without_owner_specific_adapters() {
    let definition = definition(SOURCE).unwrap();
    let source = definition.source().unwrap();
    assert!(source.contains("Accumulator<T>"));
    assert!(!source.contains("RustOnly"));
    let metadata = metadata(&definition).unwrap().to_string();
    assert!(
        metadata.contains("i16") && metadata.contains("U32"),
        "{metadata}"
    );
    let layout = layout_tokens(&definition).unwrap().unwrap().to_string();
    assert!(layout.contains("Accumulator < i16 >") && layout.contains("Accumulator < u32 >"));
    let calls = call_tokens(&definition).unwrap().unwrap().to_string();
    assert!(calls.contains("instance :: mutable") && calls.contains("instance :: shared"));
    assert!(!calls.contains("range"));
    assert!(
        syntax_metadata(&definition)
            .unwrap()
            .to_string()
            .contains("core::fixture::accumulator::new")
    );
}

#[test]
fn finite_mapping_rejects_incomplete_duplicate_or_unrepresentable_instances() {
    for (needle, replacement, diagnostic) in [
        ("i16, u32", "", "cannot be empty"),
        ("i16, u32", "i16, i16", "duplicate native instance"),
        ("i16, u32", "Unknown", "native scalar"),
        ("#[rils_instances(i16, u32)]", "", "exactly one"),
        (
            "pub struct Accumulator<T>",
            "pub struct Accumulator<T, U>",
            "one type parameter",
        ),
        ("{ value: T }", "{ pub value: T }", "expose Rust fields"),
    ] {
        let error = definition(&SOURCE.replace(needle, replacement))
            .err()
            .expect("invalid mapping accepted");
        assert!(error.to_string().contains(diagnostic), "{error}");
    }
}

#[test]
fn syntax_entries_and_unsupported_calls_report_declaration_errors() {
    let bad = definition(&SOURCE.replace("fixture, new", "fixture, read")).unwrap();
    assert!(
        syntax_metadata(&bad)
            .unwrap_err()
            .to_string()
            .contains("Self constructor")
    );
    let bad = definition(&SOURCE.replace("fn read(&self)", "fn read(self)")).unwrap();
    assert!(
        call_tokens(&bad)
            .unwrap_err()
            .to_string()
            .contains("borrowed receiver")
    );
    for (needle, replacement, diagnostic) in [
        (
            "fn read(&self)",
            "fn read(&self, value: String)",
            "unsupported native instance input",
        ),
        (
            "-> Option<T>",
            "-> Option<Option<T>>",
            "Option output requires",
        ),
    ] {
        let bad = definition(&SOURCE.replace(needle, replacement)).unwrap();
        let error = call_tokens(&bad).unwrap_err();
        assert!(error.to_string().contains(diagnostic), "{error}");
    }
}
