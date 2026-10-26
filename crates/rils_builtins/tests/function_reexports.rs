use rils_builtins::builtin_function;

#[test]
fn qualified_function_lookup_follows_declared_module_exports() {
    for (qualified, canonical) in [
        ("core::option::Some", "Some"),
        ("core::result::Ok", "Ok"),
        ("core::result::Err", "Err"),
        ("core::result::is_ok", "is_ok"),
    ] {
        assert!(
            std::ptr::eq(
                builtin_function(qualified).unwrap(),
                builtin_function(canonical).unwrap(),
            ),
            "{qualified}"
        );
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
