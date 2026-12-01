use rils_frontend::{lex, parse, semantic::DeclarationTypeResolver};
use std::collections::HashSet;

#[test]
fn deferred_layout_evidence_retains_predicates_and_ignores_unrelated_declarations() {
    let base = parse(lex(include_str!("fixtures/layout_contracts/base.rils")).unwrap()).unwrap();
    let changed =
        parse(lex(include_str!("fixtures/layout_contracts/changed_bound.rils")).unwrap()).unwrap();
    let unrelated =
        parse(lex(include_str!("fixtures/layout_contracts/unrelated.rils")).unwrap()).unwrap();
    let owners = HashSet::from(["Item".to_owned()]);
    let before =
        DeclarationTypeResolver::from_programs([(&[][..], &base)]).layout_trait_contract(&owners);
    let after = DeclarationTypeResolver::from_programs([(&[][..], &base), (&[][..], &unrelated)])
        .layout_trait_contract(&owners);
    let changed = DeclarationTypeResolver::from_programs([(&[][..], &changed)])
        .layout_trait_contract(&owners);
    assert!(before == after);
    assert!(before != changed);
}
