use rils_frontend::analysis::analyze;

#[test]
fn valid_nll_reborrow_and_disjoint_fields_produce_no_diagnostics() {
    let source = include_str!("fixtures/exclusive_mut_borrow/valid.rils");
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );
}

#[test]
fn loop_backedge_retains_borrow_across_iterations() {
    let source = r#"
        fn bad() {
            let mut x = 0;
            let r = &mut x;
            let mut i = 0;
            while i < 2 {
                x = 1;
                *r = *r + 1;
                i = i + 1;
            }
        }
    "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.iter().any(|d| d
            .message
            .contains("cannot assign to `x` because it is borrowed")),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn early_drops_are_recorded_for_dead_reference_bindings() {
    let source = r#"
        fn check() -> i32 {
            let mut x = 1;
            let r = &mut x;
            *r = 42;
            let y = x;
            y
        }
    "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert!(
        analysis.typeck_results.has_early_drops(),
        "expected NLL early drop to be recorded after `*r = 42;`"
    );
}
