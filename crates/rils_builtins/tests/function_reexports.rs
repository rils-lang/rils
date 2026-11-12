use rils_builtins::builtin_function;

#[test]
fn enum_variant_imports_preserve_the_declaring_enum() {
    for (qualified, canonical) in [
        ("core::option::Some", "Some"),
        ("core::result::Ok", "Ok"),
        ("core::result::Err", "Err"),
        ("core::option::None", "None"),
    ] {
        assert!(
            std::ptr::eq(
                rils_builtins::builtin_variant(qualified).unwrap().1,
                rils_builtins::builtin_variant(canonical).unwrap().1,
            ),
            "{qualified}"
        );
        assert!(builtin_function(qualified).is_none());
        assert!(builtin_function(canonical).is_none());
    }
    for path in [
        "std::fs::Ok",
        "core::result::Some",
        "missing::Err",
        "core::result::Result",
    ] {
        assert!(builtin_function(path).is_none(), "{path}");
    }
}

#[test]
fn sum_extraction_is_exposed_only_as_a_declared_member() {
    for method in ["unwrap", "unwrap_or"] {
        assert!(builtin_function(method).is_none());
        for module in ["core::option", "core::result"] {
            assert!(builtin_function(&format!("{module}::{method}")).is_none());
            assert!(!rils_builtins::builtin_module_members(module).contains(&method));
        }
        for owner in ["Option", "Result"] {
            let member = rils_builtins::builtin_member(owner, method).unwrap();
            let (actual, _) =
                rils_builtins::native_member_owner(member.native_symbol.unwrap()).unwrap();
            assert_eq!(actual.path, owner);
        }
    }
}
