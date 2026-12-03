use rils_frontend::analysis::analyze;

fn source(case: &str, order: [usize; 3]) -> String {
    let template =
        include_str!("fixtures/receiver_identity/declarations.rils").replace("\r\n", "\n");
    let (header, rest) = template.split_once("// receiver impls\n").unwrap();
    let (implementations, tail) = rest.split_once("// receiver uses\n").unwrap();
    let implementations = implementations
        .split("// next receiver\n")
        .collect::<Vec<_>>();
    format!(
        "{header}{}{}{}{tail}",
        implementations[order[0]], implementations[order[1]], implementations[order[2]]
    )
    .replace("__CASE__", case)
}

#[test]
fn ownership_receiver_modes_follow_eligible_traits_in_every_declaration_order() {
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        for (case, expected) in [
            (include_str!("fixtures/receiver_identity/shared.rils"), None),
            (
                include_str!("fixtures/receiver_identity/owned.rils"),
                Some("moved"),
            ),
            (
                include_str!("fixtures/receiver_identity/mutable.rils"),
                Some("immutable"),
            ),
            (
                include_str!("fixtures/receiver_identity/bound_shared.rils"),
                Some("bound method values cannot capture a local reference"),
            ),
            (
                include_str!("fixtures/receiver_identity/bound_owned.rils"),
                None,
            ),
            (
                include_str!("fixtures/receiver_identity/bound_owned_move.rils"),
                Some("moved"),
            ),
            (
                include_str!("fixtures/receiver_identity/bound_mutable.rils"),
                Some("bound method values cannot capture a local reference"),
            ),
            (
                include_str!("fixtures/receiver_identity/multiple_mutable.rils"),
                Some("more than once at a time"),
            ),
            (
                include_str!("fixtures/receiver_identity/inherent.rils"),
                None,
            ),
            (
                include_str!("fixtures/receiver_identity/qualified.rils"),
                None,
            ),
            (
                include_str!("fixtures/receiver_identity/argument_owned.rils"),
                Some("moved"),
            ),
            (
                include_str!("fixtures/receiver_identity/generic_owned.rils"),
                Some("moved"),
            ),
            (
                include_str!("fixtures/receiver_identity/generic_shared.rils"),
                None,
            ),
        ] {
            let source = source(case, order);
            let analysis = analyze(&source).unwrap();
            match expected {
                None => assert!(
                    analysis.diagnostics.is_empty(),
                    "order={order:?}\n{source}\n{:?}",
                    analysis.diagnostics
                ),
                Some(expected) => assert!(
                    analysis
                        .ownership_diagnostics
                        .iter()
                        .any(|diagnostic| diagnostic.message.contains(expected)),
                    "order={order:?}\n{source}\n{:?}",
                    analysis.diagnostics
                ),
            }
        }
    }
}

#[test]
fn receiver_identity_does_not_merge_ambiguous_traits_even_with_equal_modes() {
    for case in [
        include_str!("fixtures/receiver_identity/ambiguous.rils"),
        include_str!("fixtures/receiver_identity/same_mode_ambiguous.rils"),
    ] {
        for order in [[0, 1, 2], [2, 1, 0]] {
            let source = source(case, order);
            let analysis = analyze(&source).unwrap();
            assert!(
                analysis
                    .diagnostics
                    .iter()
                    .any(|d| d.message.contains("ambiguous")),
                "{source}\n{:?}",
                analysis.diagnostics
            );
            assert!(
                analysis.ownership_diagnostics.is_empty(),
                "an ambiguous method must not select an arbitrary receiver: {:?}",
                analysis.ownership_diagnostics
            );
        }
    }
}
