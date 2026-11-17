use rils_frontend::{
    Type, lex, parse,
    semantic::{DeclarationTypeResolver, TraitObligation},
};

fn resolver() -> DeclarationTypeResolver {
    let program = parse(lex(include_str!("fixtures/strict_impl_matching.rils")).unwrap()).unwrap();
    DeclarationTypeResolver::from_programs([(&[][..], &program)])
}

fn named(name: &str, arguments: Vec<Type>) -> Type {
    Type::Named {
        name: name.into(),
        arguments,
    }
}

fn wrapper(inner: Type) -> Type {
    named("Wrapper", vec![inner])
}

fn array(element: Type, length: usize) -> Type {
    Type::Array {
        element: Box::new(element),
        length,
    }
}

fn reference(inner: Type, mutable: bool) -> Type {
    Type::Reference {
        inner: Box::new(inner),
        mutable,
    }
}

#[test]
fn concrete_impls_cannot_prove_nested_generic_obligations() {
    let resolver = resolver();
    for parameter in [
        Type::Variable("T".into()),
        Type::BoundVariable {
            name: "T".into(),
            bounds: vec![Type::named("Clone")],
        },
        Type::Unknown,
    ] {
        for (inner, required) in [
            (parameter.clone(), "Inspect"),
            (Type::Option(Box::new(parameter.clone())), "OptionShape"),
            (
                Type::Result(Box::new(parameter.clone()), Box::new(Type::Bool)),
                "ResultShape",
            ),
            (
                Type::Tuple(vec![parameter.clone(), Type::Bool]),
                "TupleShape",
            ),
            (array(parameter.clone(), 3), "ArrayShape"),
            (
                reference(Type::Slice(Box::new(parameter.clone())), false),
                "SliceShape",
            ),
            (
                Type::function(vec![parameter.clone()], Type::Bool),
                "FunctionShape",
            ),
        ] {
            let target = wrapper(inner);
            assert_eq!(
                resolver.trait_obligation(&target, &Type::named(required)),
                TraitObligation::Unsatisfied,
                "{target}: {required}"
            );
        }
    }
}

#[test]
fn impl_matching_preserves_shapes_and_repeated_parameter_identity() {
    let resolver = resolver();
    let t = Type::Variable("T".into());
    let u = Type::Variable("U".into());
    let symbolic = |length: &str| Type::ArrayParameter {
        element: Box::new(t.clone()),
        length: length.into(),
    };
    for (target, required, satisfied) in [
        (wrapper(Type::I32), Type::named("Inspect"), true),
        (
            wrapper(Type::Option(Box::new(Type::I32))),
            Type::named("OptionShape"),
            true,
        ),
        (
            wrapper(Type::Result(Box::new(Type::I32), Box::new(Type::Bool))),
            Type::named("ResultShape"),
            true,
        ),
        (
            wrapper(Type::Tuple(vec![Type::I32, Type::Bool])),
            Type::named("TupleShape"),
            true,
        ),
        (
            wrapper(array(Type::I32, 3)),
            Type::named("ArrayShape"),
            true,
        ),
        (
            wrapper(array(Type::I32, 4)),
            Type::named("ArrayShape"),
            false,
        ),
        (
            wrapper(reference(Type::Slice(Box::new(Type::I32)), false)),
            Type::named("SliceShape"),
            true,
        ),
        (
            wrapper(Type::function(vec![Type::I32], Type::Bool)),
            Type::named("FunctionShape"),
            true,
        ),
        (
            wrapper(reference(array(Type::I32, 3), false)),
            Type::named("SliceShape"),
            false,
        ),
        (
            wrapper(reference(Type::Slice(Box::new(Type::I32)), true)),
            Type::named("SliceShape"),
            false,
        ),
        (
            wrapper(Type::Function {
                parameters: None,
                return_type: Box::new(Type::Bool),
            }),
            Type::named("FunctionShape"),
            false,
        ),
        (
            wrapper(t.clone()),
            named("FixedArgument", vec![u.clone()]),
            false,
        ),
        (wrapper(t.clone()), named("Relation", vec![t.clone()]), true),
        (
            wrapper(t.clone()),
            named("Relation", vec![Type::I32]),
            false,
        ),
        (
            wrapper(Type::I32),
            named("Relation", vec![t.clone()]),
            false,
        ),
        (wrapper(t.clone()), Type::named("Reflexive"), true),
        (
            named(
                "Pair",
                vec![Type::Variable("B".into()), Type::Variable("A".into())],
            ),
            Type::named("Reflexive"),
            true,
        ),
        (
            named("Pair", vec![t.clone(), t.clone()]),
            Type::named("Repeated"),
            true,
        ),
        (
            named(
                "Pair",
                vec![
                    Type::BoundVariable {
                        name: "T".into(),
                        bounds: vec![Type::named("Clone")],
                    },
                    t.clone(),
                ],
            ),
            Type::named("Repeated"),
            true,
        ),
        (
            named("Pair", vec![t.clone(), u.clone()]),
            Type::named("Repeated"),
            false,
        ),
        (
            named("Pair", vec![t.clone(), Type::I32]),
            Type::named("Repeated"),
            false,
        ),
        (
            named("Pair", vec![array(Type::I32, 3), array(Type::I32, 3)]),
            Type::named("ArrayPair"),
            true,
        ),
        (
            named("Pair", vec![array(Type::I32, 3), array(Type::I32, 4)]),
            Type::named("ArrayPair"),
            false,
        ),
        (
            named("Pair", vec![symbolic("L"), symbolic("L")]),
            Type::named("ArrayPair"),
            true,
        ),
        (
            named("Pair", vec![symbolic("L"), symbolic("M")]),
            Type::named("ArrayPair"),
            false,
        ),
        (
            named("Pair", vec![symbolic("L"), array(t.clone(), 3)]),
            Type::named("ArrayPair"),
            false,
        ),
        (wrapper(t.clone()), Type::named("Conditional"), false),
        (
            wrapper(Type::BoundVariable {
                name: "T".into(),
                bounds: vec![Type::named("Clone")],
            }),
            Type::named("Conditional"),
            true,
        ),
    ] {
        let expected = if satisfied {
            TraitObligation::Satisfied
        } else {
            TraitObligation::Unsatisfied
        };
        assert_eq!(
            resolver.trait_obligation(&target, &required),
            expected,
            "{target}: {required}"
        );
    }
}

#[test]
fn projections_and_method_candidates_require_an_applicable_impl() {
    let resolver = resolver();
    let generic = wrapper(Type::Variable("T".into()));
    let projection = Type::Associated {
        base: Box::new(generic.clone()),
        trait_name: Some("Inspect".into()),
        trait_arguments: vec![],
        name: "Item".into(),
        arguments: vec![],
    };
    assert_eq!(resolver.resolve(&projection, &[]), projection);
    assert!(resolver.member_candidates(&generic, "inspect").is_none());
    for (inner, owner) in [(Type::I32, "Inspect"), (Type::Bool, "OtherInspect")] {
        assert_eq!(
            resolver.member_candidates(&wrapper(inner), "inspect"),
            Some(vec![(Type::named(owner), TraitObligation::Satisfied)])
        );
    }
}

#[test]
fn method_arguments_complete_the_impl_before_proving_its_bounds() {
    let resolver = resolver();
    let concrete = wrapper(Type::I32);
    assert_eq!(
        resolver.trait_obligation(&concrete, &named("Check", vec![Type::Variable("U".into())])),
        TraitObligation::Unsatisfied
    );
    let candidates =
        resolver.member_call_candidates(&concrete, "check", &[reference(concrete.clone(), false)]);
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].0, named("Check", vec![Type::I32]));
    assert!(
        resolver
            .member_call_candidates(&concrete, "check", &[reference(wrapper(Type::Bool), false)])
            .is_empty()
    );
    assert!(
        resolver
            .member_call_candidates(
                &wrapper(Type::Variable("T".into())),
                "check",
                &[reference(concrete, false)]
            )
            .is_empty()
    );

    // The caller's U and the impl's unbound U have distinct scopes.
    let caller = wrapper(Type::Variable("U".into()));
    let candidates = resolver.member_call_candidates(
        &caller,
        "compare",
        &[reference(Type::I32, false), reference(Type::I32, true)],
    );
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].0, named("RepeatedArguments", vec![Type::I32]));
    assert!(
        resolver
            .member_call_candidates(
                &caller,
                "compare",
                &[
                    reference(Type::Variable("U".into()), false),
                    reference(Type::I32, false)
                ]
            )
            .is_empty()
    );
}
