use rils_bytecode::{BytecodeHost, BytecodeModule, VmLayoutKind, compile};
use rils_frontend::types::{IntegerType, Type};

fn assert_parity_true(name: &str, source: &str) {
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|err| panic!("interpreter rejected {name}: {err}"));
    let compiled = compile(source).unwrap_or_else(|err| panic!("compiler rejected {name}: {err}"));
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let stripped = BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap()).unwrap();

    for (backend, value) in [
        ("interpreter", interpreted),
        (
            "vm",
            compiled
                .execute_value()
                .unwrap_or_else(|err| panic!("vm rejected {name}: {err}")),
        ),
        (
            "loaded",
            loaded
                .execute_value()
                .unwrap_or_else(|err| panic!("loaded vm rejected {name}: {err}")),
        ),
        (
            "stripped",
            stripped
                .execute_value()
                .unwrap_or_else(|err| panic!("stripped vm rejected {name}: {err}")),
        ),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name} ({backend})");
    }
}

#[test]
fn static_native_abi_happy_paths_match_across_all_backends() {
    for (name, source) in [
        (
            "tier1 numeric and float matrix",
            include_str!("fixtures/static_native_abi/tier1_numeric_float.rils"),
        ),
        (
            "tier1 numeric conversion errors and float bits",
            include_str!("fixtures/static_native_abi/tier1_numeric_conversions.rils"),
        ),
        (
            "tier1 string methods and cursors",
            include_str!("fixtures/static_native_abi/tier1_string_cursors.rils"),
        ),
        (
            "tier2/3 option and result callbacks",
            include_str!("fixtures/static_native_abi/tier2_option_result_callbacks.rils"),
        ),
        (
            "tier2 collections, indexing, chunk splits, and custom keys",
            include_str!("fixtures/static_native_abi/tier2_collections_matrix.rils"),
        ),
    ] {
        assert_parity_true(name, source);
    }
}

#[test]
fn static_native_abi_failure_paths_agree_across_all_backends() {
    for (name, source, expected_substrings) in [
        (
            "vec structural mutation while element borrowed",
            include_str!("fixtures/static_native_abi/err_vec_mutate_while_elem_borrowed.rils"),
            &["referenced", "mutate", "borrow"][..],
        ),
        (
            "vec element write while iterated",
            include_str!("fixtures/static_native_abi/err_vec_write_while_iterated.rils"),
            &["iterator", "borrowed"][..],
        ),
        (
            "vec reference escape",
            include_str!("fixtures/static_native_abi/err_vec_ref_escape.rils"),
            &["escape", "reference", "scope"][..],
        ),
        (
            "map reference escape",
            include_str!("fixtures/static_native_abi/err_map_ref_escape.rils"),
            &["escape", "reference", "scope"][..],
        ),
        (
            "option callback runtime error propagation",
            include_str!("fixtures/static_native_abi/err_option_callback_error.rils"),
            &["bounds", "index"][..],
        ),
        (
            "btree ord callback runtime error propagation",
            include_str!("fixtures/static_native_abi/err_ord_callback_error.rils"),
            &["bounds", "index"][..],
        ),
    ] {
        let interp_err = rils_runtime::eval_value(source)
            .expect_err(&format!("interpreter unexpectedly accepted {name}"))
            .to_string();
        let (vm_err, loaded_err) = match compile(source) {
            Err(error) => {
                let msg = error.to_string();
                (msg.clone(), msg)
            }
            Ok(compiled) => {
                let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
                let vm_err = compiled
                    .execute_value()
                    .expect_err(&format!("vm unexpectedly accepted {name}"))
                    .to_string();
                let loaded_err = loaded
                    .execute_value()
                    .expect_err(&format!("loaded vm unexpectedly accepted {name}"))
                    .to_string();
                (vm_err, loaded_err)
            }
        };
        for (backend, msg) in [
            ("interpreter", interp_err),
            ("vm", vm_err),
            ("loaded", loaded_err),
        ] {
            let lower = msg.to_lowercase();
            assert!(
                expected_substrings
                    .iter()
                    .any(|needle| lower.contains(needle)),
                "{name} ({backend}): unexpected error `{msg}`"
            );
        }
    }
}

#[test]
fn all_seven_collections_and_cursors_link_to_8_byte_vm_layouts() {
    let source = r#"
        pub fn probe() -> usize {
            let v: Vec<i32> = Vec::new();
            let dq: VecDeque<i32> = VecDeque::new();
            let bh: BinaryHeap<i32> = BinaryHeap::new();
            let hm: HashMap<i32, string> = HashMap::new();
            let hs: HashSet<i32> = HashSet::new();
            let bm: BTreeMap<i32, string> = BTreeMap::new();
            let bs: BTreeSet<i32> = BTreeSet::new();
            let _it = "a,b".split(",");
            v.len() + dq.len() + bh.len() + hm.len() + hs.len() + bm.len() + bs.len()
        }
    "#;
    let module = compile(source).unwrap();
    let linked = module.link(&BytecodeHost::standard()).unwrap();
    let table = linked.layout_table();

    let i32_ty = Type::Integer(IntegerType::I32);
    for ty in [
        Type::Named {
            name: "Vec".into(),
            arguments: vec![i32_ty.clone()],
        },
        Type::Named {
            name: "VecDeque".into(),
            arguments: vec![i32_ty.clone()],
        },
        Type::Named {
            name: "BinaryHeap".into(),
            arguments: vec![i32_ty.clone()],
        },
        Type::Named {
            name: "HashMap".into(),
            arguments: vec![i32_ty.clone(), Type::String],
        },
        Type::Named {
            name: "HashSet".into(),
            arguments: vec![i32_ty.clone()],
        },
        Type::Named {
            name: "BTreeMap".into(),
            arguments: vec![i32_ty.clone(), Type::String],
        },
        Type::Named {
            name: "BTreeSet".into(),
            arguments: vec![i32_ty.clone()],
        },
    ] {
        let id = table
            .layout_id(&ty)
            .unwrap_or_else(|| panic!("missing layout for {ty}"));
        let layout = table.get(id);
        assert!(
            matches!(layout.kind, VmLayoutKind::VmCollection { .. }),
            "expected VmCollection for {ty}, got {:?}",
            layout.kind
        );
        assert_eq!(layout.size, 8, "VmCollection {ty} must be 8 bytes");
    }

    let iter_ty = Type::Named {
        name: "Iter".into(),
        arguments: vec![Type::str_ref()],
    };
    let iter_id = table
        .layout_id(&iter_ty)
        .expect("missing Iter<&str> layout");
    let iter_layout = table.get(iter_id);
    assert!(matches!(iter_layout.kind, VmLayoutKind::VmCursor { .. }));
    assert!(
        iter_layout.size <= 64 && iter_layout.size >= 32,
        "inline zero-Box VmCursor must fit in <= 64 bytes, got {}",
        iter_layout.size
    );
}
