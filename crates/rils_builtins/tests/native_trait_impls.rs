use rils_builtins::{BUILTINS, BuiltinKind, builtin, native_implements, native_implements_with};

#[test]
fn every_declaration_exposes_its_trait_implementations_and_requirements() {
    let mut implementation_count = 0;
    for declaration in BUILTINS {
        let mut traits = std::collections::BTreeSet::new();
        for implementation in declaration.trait_impls {
            implementation_count += 1;
            assert_eq!(implementation.type_name, declaration.path);
            assert!(traits.insert(implementation.trait_name));
            for (parameter, _) in implementation.requirements {
                assert!(declaration.type_parameters.contains(parameter));
            }
            assert!(native_implements_with(
                declaration.path,
                implementation.trait_name,
                |_, _| true,
            ));
            assert_eq!(
                native_implements(declaration.path, implementation.trait_name),
                implementation.requirements.is_empty(),
            );
            for rejected in implementation.requirements {
                assert!(!native_implements_with(
                    declaration.path,
                    implementation.trait_name,
                    |parameter, bound| (parameter, bound) != *rejected,
                ));
            }
        }
        for member in declaration.members {
            if let Some(trait_name) = member.trait_name {
                assert!(
                    traits.contains(trait_name),
                    "{}::{} is exported from {trait_name} without its implementation",
                    declaration.path,
                    member.name,
                );
            }
        }
    }
    assert!(implementation_count > 0);
}

#[test]
fn every_numeric_family_declaration_is_in_the_shared_catalog() {
    for family in [
        rils_builtins::native_definitions::integer::DECLARATIONS,
        rils_builtins::native_definitions::float::DECLARATIONS,
    ] {
        assert!(!family.is_empty());
        for declaration in family {
            let published = builtin(declaration.path).expect("published numeric type");
            assert_eq!(published.kind, BuiltinKind::Primitive);
            assert_eq!(published.trait_impls, declaration.trait_impls);
            assert!(!published.trait_impls.is_empty());
        }
    }
}

#[test]
fn collection_and_range_impls_do_not_require_separate_registration() {
    for owner in [
        "Vec",
        "VecDeque",
        "BinaryHeap",
        "BTreeMap",
        "BTreeSet",
        "HashMap",
        "HashSet",
    ] {
        assert!(native_implements(owner, "IntoIterator"), "{owner}");
    }
    for owner in [
        "Iter",
        "VecDequeIntoIter",
        "BinaryHeapIntoIter",
        "BTreeMapIntoIter",
        "BTreeSetIntoIter",
        "HashMapIntoIter",
        "HashSetIntoIter",
    ] {
        assert!(native_implements(owner, "Iterator"), "{owner}");
    }
    let range = builtin("Range").unwrap();
    assert_eq!(range.trait_impls.len(), 3);
    for trait_name in ["Clone", "PartialEq", "Iterator"] {
        assert!(native_implements("Range", trait_name));
    }
    // Rust bounds are checked for the declared concrete instances, not exposed
    // as language requirements. Consumers must check the instance list as well.
    assert!(range.trait_impls.iter().all(|i| i.requirements.is_empty()));
    assert_eq!(range.native_instances.len(), 12);
    assert!(
        range
            .native_instances
            .contains(&rils_builtins::type_pattern!(Range<i16>))
    );
    assert!(
        !range
            .native_instances
            .contains(&rils_builtins::type_pattern!(Range<f64>))
    );
    assert_eq!(
        range.syntax_constructors,
        &[("range", "core::iter::range::from_bounds")]
    );
    assert!(!native_implements("user::Vec", "IntoIterator"));
    assert!(!native_implements_with("Missing", "Iterator", |_, _| true));
}

#[test]
fn rc_is_clone_without_requiring_clone_for_its_value() {
    assert!(native_implements("Rc", "Clone"));
}

#[test]
fn native_trait_markers_cover_only_supported_types() {
    for trait_name in ["Clone", "Copy", "Default", "Eq", "Hash"] {
        assert_eq!(
            builtin(trait_name).map(|item| item.kind),
            Some(BuiltinKind::Trait)
        );
    }
    for number in [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
    ] {
        for trait_name in ["Clone", "Copy", "Default", "Eq", "Hash"] {
            assert!(
                native_implements(number, trait_name),
                "{number}: {trait_name}"
            );
        }
    }
    for number in ["f32", "f64"] {
        for trait_name in ["Clone", "Copy", "Default"] {
            assert!(
                native_implements(number, trait_name),
                "{number}: {trait_name}"
            );
        }
        for trait_name in ["Eq", "Hash"] {
            assert!(
                !native_implements(number, trait_name),
                "{number}: {trait_name}"
            );
        }
    }
    for trait_name in ["Clone", "Default", "Eq", "Hash"] {
        assert!(
            native_implements("string", trait_name),
            "string: {trait_name}"
        );
    }
    assert!(!native_implements("string", "Copy"));
    assert!(!native_implements("Option", "Copy"));
    assert!(!native_implements("Result", "Copy"));

    for (type_name, trait_name, arguments, expected) in [
        ("Option", "Clone", [true, false], true),
        ("Option", "Copy", [true, false], true),
        ("Option", "Copy", [false, false], false),
        ("Result", "Clone", [true, true], true),
        ("Result", "Clone", [true, false], false),
        ("Result", "Copy", [true, true], true),
        ("Result", "Copy", [false, true], false),
    ] {
        assert_eq!(
            native_implements_with(type_name, trait_name, |parameter, _| match parameter {
                "T" => arguments[0],
                "E" => arguments[1],
                _ => false,
            }),
            expected,
            "{type_name}: {trait_name}"
        );
    }
}
