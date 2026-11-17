use rils_bytecode::{BytecodeModule, compile};

fn source(order: [usize; 3], uses: Option<&str>) -> String {
    let template = include_str!("fixtures/receiver_identity/valid.rils").replace("\r\n", "\n");
    let (header, rest) = template.split_once("// receiver impls\n").unwrap();
    let (implementations, tail) = rest.split_once("// receiver uses\n").unwrap();
    let implementations = implementations
        .split("// next receiver\n")
        .collect::<Vec<_>>();
    format!(
        "{header}{}{}{}{}",
        implementations[order[0]],
        implementations[order[1]],
        implementations[order[2]],
        uses.unwrap_or(tail)
    )
}

#[test]
fn receiver_identity_agrees_across_interpreter_vm_and_loaded_bytecode() {
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let source = source(order, None);
        let interpreted =
            rils_runtime::eval_value(&source).unwrap_or_else(|e| panic!("{order:?}: {e}"));
        let compiled = compile(&source).unwrap_or_else(|e| panic!("{order:?}: {e}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for (mode, value) in [
            ("interpreter", interpreted),
            ("vm", compiled.execute_value().unwrap()),
            ("loaded", loaded.execute_value().unwrap()),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{order:?} {mode}");
        }
    }
}

#[test]
fn receiver_identity_rejections_agree_at_both_entry_points() {
    for (case, expected) in [
        (
            include_str!("fixtures/receiver_identity/owned_move.rils"),
            "moved",
        ),
        (
            include_str!("fixtures/receiver_identity/immutable.rils"),
            "immutable",
        ),
        (
            include_str!("fixtures/receiver_identity/bound_shared.rils"),
            "bound method values cannot capture a local reference",
        ),
    ] {
        for order in [[0, 1, 2], [2, 1, 0]] {
            let source = source(order, Some(case));
            for (mode, error) in [
                (
                    "interpreter",
                    rils_runtime::eval_value(&source).unwrap_err().to_string(),
                ),
                (
                    "compiler",
                    compile(&source)
                        .err()
                        .expect("invalid receiver use")
                        .to_string(),
                ),
            ] {
                assert!(error.contains(expected), "{order:?} {mode}: {error}");
            }
        }
    }
}
