use rils_builtins::{BUILTINS, BuiltinKind, BuiltinLayout, TypePattern, builtin};

#[test]
fn every_type_has_an_explicit_layout_contract() {
    for declaration in BUILTINS {
        assert_eq!(
            declaration.layout.is_some(),
            matches!(
                declaration.kind,
                BuiltinKind::Primitive | BuiltinKind::Struct | BuiltinKind::Enum
            ) && declaration.structural_sequence.is_none()
                && declaration.path != "str",
            "{}",
            declaration.path,
        );
    }
}

#[test]
fn native_storage_and_iterator_headers_do_not_require_argument_sizes() {
    for name in [
        "Box",
        "Rc",
        "Weak",
        "Cell",
        "RefCell",
        "Vec",
        "VecDeque",
        "BinaryHeap",
        "HashMap",
        "HashSet",
        "BTreeMap",
        "BTreeSet",
        "Iter",
        "VecDequeIntoIter",
        "BinaryHeapIntoIter",
        "HashMapIntoIter",
        "HashSetIntoIter",
        "BTreeMapIntoIter",
        "BTreeSetIntoIter",
        "Formatter",
        "string",
    ] {
        assert!(
            matches!(
                builtin(name).unwrap().layout,
                Some(BuiltinLayout::Independent)
            ),
            "{name}"
        );
    }
}

#[test]
fn sum_and_private_finite_instance_fields_remain_inline_dependencies() {
    for (name, expected) in [
        ("Option", vec![TypePattern::Generic("T")]),
        (
            "Result",
            vec![TypePattern::Generic("T"), TypePattern::Generic("E")],
        ),
        (
            "Range",
            vec![TypePattern::Generic("T"), TypePattern::Generic("T")],
        ),
    ] {
        let Some(BuiltinLayout::Inline(fields)) = builtin(name).unwrap().layout else {
            panic!("{name} must retain its field dependencies");
        };
        assert_eq!(fields, expected, "{name}");
    }
}
