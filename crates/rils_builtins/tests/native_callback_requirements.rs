#[test]
fn collection_callback_dependencies_follow_exported_native_symbols() {
    let callbacks = rils_builtins::native_definitions::FIXED_CALLBACK_REQUIREMENTS;
    let expected = [
        (
            "HashMap",
            &[
                "insert",
                "remove",
                "contains_key",
                "get",
                "get_mut",
                "get_key_value",
                "get_cloned",
            ][..],
        ),
        (
            "HashSet",
            &[
                "insert",
                "remove",
                "get",
                "contains",
                "is_subset",
                "is_superset",
                "is_disjoint",
                "union",
                "intersection",
                "difference",
                "symmetric_difference",
            ][..],
        ),
    ];
    for (owner, members) in expected {
        for member in members {
            let symbol = rils_builtins::builtin_member(owner, member)
                .unwrap()
                .native_symbol
                .unwrap();
            assert!(
                callbacks.contains(&(
                    symbol,
                    "core::hash::Hash",
                    "hash",
                    "core::hash::DefaultHasher"
                )),
                "{owner}::{member}"
            );
        }
    }
}
