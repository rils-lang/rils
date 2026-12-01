use rils_builtins::{BuiltinKind, builtin};

#[test]
fn comparison_contracts_are_exported_from_standard_library_declarations() {
    let ordering = builtin("Ordering").expect("Ordering declaration");
    assert_eq!(ordering.kind, BuiltinKind::Enum);
    for variant in ["Less", "Equal", "Greater"] {
        assert!(ordering.member(variant).is_some(), "missing {variant}");
    }
    let partial = builtin("PartialOrd").expect("PartialOrd declaration");
    assert_eq!(partial.kind, BuiltinKind::Trait);
    assert!(partial.member("partial_cmp").is_some());
    assert_eq!(partial.type_parameters, &["Rhs"]);
    assert_eq!(partial.supertraits, &["PartialEq<Rhs>"]);
    let total = builtin("Ord").expect("Ord declaration");
    assert_eq!(total.kind, BuiltinKind::Trait);
    assert!(total.member("cmp").is_some());
    assert!(total.supertraits.contains(&"Eq"));
    assert!(total.supertraits.contains(&"PartialOrd"));
}

#[test]
fn primitive_ordering_capabilities_follow_rust_total_order() {
    for name in ["i8", "i32", "u64", "bool", "char", "()", "string"] {
        assert!(rils_builtins::native_implements(name, "Ord"), "{name}");
        assert!(
            rils_builtins::native_implements(name, "PartialOrd"),
            "{name}"
        );
    }
    for name in ["f32", "f64"] {
        assert!(
            rils_builtins::native_implements(name, "PartialOrd"),
            "{name}"
        );
        assert!(!rils_builtins::native_implements(name, "Ord"), "{name}");
    }
}
