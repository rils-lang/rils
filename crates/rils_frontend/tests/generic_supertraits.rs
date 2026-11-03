use rils_frontend::{
    Type, lex, parse,
    semantic::{DeclarationTypeResolver, TraitObligation},
};

#[test]
fn generic_parents_preserve_arguments_defaults_and_projection_owners() {
    let program = parse(lex(include_str!("fixtures/generic_supertraits.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let instance = |name: &str, ty: Type| Type::Named {
        name: name.into(),
        arguments: vec![ty],
    };
    let child = instance("Imported", Type::I32);
    let target = Type::BoundVariable {
        name: "T".into(),
        bounds: vec![child.clone()],
    };
    assert_eq!(
        resolver.trait_obligation(&target, &instance("api::Parent", Type::I32)),
        TraitObligation::Satisfied
    );
    assert_eq!(
        resolver.trait_obligation(&target, &instance("api::Parent", Type::F64)),
        TraitObligation::Unsatisfied
    );
    let candidates = resolver.bound_member_candidates(&[child], &target, "test");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].0, instance("api::Parent", Type::I32));
    assert!(
        candidates[0].1.to_string().contains("&i32"),
        "{:?}",
        candidates
    );
    let nested =
        resolver.bound_member_candidates(&[instance("api::Nested", Type::I32)], &target, "test");
    assert_eq!(
        nested[0].0,
        instance("api::Parent", instance("Vec", Type::I32))
    );
    let projection = resolver.qualify_projections(
        &Type::Associated {
            base: Box::new(Type::Variable("T".into())),
            trait_name: None,
            trait_arguments: Vec::new(),
            name: "Output".into(),
            arguments: Vec::new(),
        },
        &std::collections::HashMap::from([("T".into(), vec![instance("Imported", Type::I32)])]),
        &[],
    );
    assert!(
        matches!(projection, Type::Associated { trait_name: Some(owner), trait_arguments, .. }
        if owner == "api::Parent" && trait_arguments == vec![Type::I32])
    );
    let default =
        resolver.bound_member_candidates(&[Type::named("api::Parent")], &Type::F64, "test");
    assert_eq!(default[0].0, instance("api::Parent", Type::F64));
}

#[test]
fn expanding_generic_parent_cycles_terminate() {
    let program = parse(lex(include_str!("fixtures/generic_supertraits.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let bounds = [Type::Named {
        name: "api::CycleA".into(),
        arguments: vec![Type::I32],
    }];
    assert_eq!(
        resolver
            .bound_member_candidates(&bounds, &Type::F64, "b")
            .len(),
        1
    );
    assert!(
        resolver
            .bound_member_candidates(&bounds, &Type::F64, "missing")
            .is_empty()
    );
}

#[test]
fn unbounded_comparison_is_rejected() {
    let source = include_str!("fixtures/unbounded_comparison.rils");
    let analysis = rils_frontend::analysis::analyze(source).unwrap();
    assert!(
        !analysis.generic_type_diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}
