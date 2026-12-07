use rils::{BytecodeModule, Value, compile, eval_value};

#[test]
fn native_borrowed_outputs_match_interpreter_vm_and_loaded_bytecode() {
    assert_all_backends(include_str!("fixtures/borrowed_iterator_outputs.rils"));
}

#[test]
fn borrowed_cursor_tuples_keep_distinct_source_provenance() {
    assert_all_backends(include_str!(
        "fixtures/declared_cursor/borrowed_tuples.rils"
    ));
}

#[test]
fn borrowed_cursor_tuple_references_cannot_escape_local_sources() {
    let source = include_str!("fixtures/declared_cursor/borrowed_tuple_escape.rils");
    assert!(
        eval_value(source).is_err(),
        "local tuple references escaped in AST"
    );
    assert!(
        compile(source).is_err(),
        "local tuple references escaped static checking"
    );
}

#[test]
fn collection_borrowed_iter_and_iter_mut_match_all_backends() {
    assert_all_backends(include_str!("fixtures/borrowed_iter_and_iter_mut.rils"));
}

#[test]
fn collection_iter_mut_enforces_mutability_borrows_and_invariants() {
    let cases = [
        (
            "immutable Vec cannot call iter_mut",
            r#"
            let v = Vec::from([1, 2]);
            for x in v.iter_mut() { *x = 0; }
            "#,
        ),
        (
            "immutable slice cannot call iter_mut",
            r#"
            fn bad(s: &[i32]) {
                for x in s.iter_mut() { *x = 0; }
            }
            let v = Vec::from([1, 2]);
            bad(&v);
            "#,
        ),
        (
            "structural mutation blocked while iter_mut is active",
            r#"
            let mut v = Vec::from([1, 2]);
            for x in v.iter_mut() {
                v.push(*x);
            }
            "#,
        ),
        (
            "structural mutation blocked while yielded &mut element is live",
            r#"
            let mut v = Vec::from([1, 2]);
            let mut it = v.iter_mut();
            let first = it.next().unwrap();
            v.push(3);
            *first = 9;
            "#,
        ),
        (
            "HashMap iter_mut keeps key immutable",
            r#"
            let mut map: HashMap<i32, i32> = HashMap::new();
            map.insert(1, 2);
            for entry in map.iter_mut() {
                *entry.0 = 9;
            }
            "#,
        ),
        (
            "BTreeMap iter_mut keeps key immutable",
            r#"
            let mut map: BTreeMap<i32, i32> = BTreeMap::new();
            map.insert(1, 2);
            for entry in map.iter_mut() {
                *entry.0 = 9;
            }
            "#,
        ),
        (
            "iter_mut iterator cannot escape local collection",
            r#"
            fn bad() -> Iter<&mut i32> {
                let mut v = Vec::from([1, 2]);
                v.iter_mut()
            }
            let _ = bad();
            "#,
        ),
        (
            "conflicting iter and iter_mut rejected",
            r#"
            let mut v = Vec::from([1, 2]);
            let mut a = v.iter_mut();
            let mut b = v.iter();
            let _ = a.next();
            let _ = b.next();
            "#,
        ),
        (
            "shared iter still rejects writing through yielded reference",
            r#"
            let mut v = Vec::from([1, 2]);
            for x in v.iter() {
                *x = 5;
            }
            "#,
        ),
        (
            "BinaryHeap does not expose iter_mut",
            r#"
            let mut h: BinaryHeap<i32> = BinaryHeap::new();
            h.push(1);
            let _ = h.iter_mut();
            "#,
        ),
        (
            "HashSet does not expose iter_mut",
            r#"
            let mut s: HashSet<i32> = HashSet::new();
            s.insert(1);
            let _ = s.iter_mut();
            "#,
        ),
        (
            "BTreeSet does not expose iter_mut",
            r#"
            let mut s: BTreeSet<i32> = BTreeSet::new();
            s.insert(1);
            let _ = s.iter_mut();
            "#,
        ),
    ];

    for (label, source) in cases {
        assert!(
            eval_value(source).is_err(),
            "expected interpreter error for case: {label}"
        );
        assert!(
            compile(source).is_err(),
            "expected bytecode compile error for case: {label}"
        );
    }
}

fn assert_all_backends(source: &str) {
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_bool(true))
    );
    let module = compile(source).unwrap();
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils::value::native_bool(true))
    );
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded.execute_value().unwrap(),
        Value::from(rils::value::native_bool(true))
    );
}
