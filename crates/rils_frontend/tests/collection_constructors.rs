use rils_frontend::{Type, analysis::analyze_program, ast::Stmt, lex, parse};

const COLLECTIONS: &[(&str, &str, usize)] = &[
    ("vector", "Vec", 1),
    ("deque", "VecDeque", 1),
    ("heap", "BinaryHeap", 1),
    ("hash_map", "HashMap", 2),
    ("tree_map", "BTreeMap", 2),
    ("hash_set", "HashSet", 1),
    ("tree_set", "BTreeSet", 1),
];

fn assert_initializers(source: &str, expected: impl Fn(&str) -> Type) {
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let mut count = 0;
    let mut statements = program.statements.iter().collect::<Vec<_>>();
    while let Some(statement) = statements.pop() {
        if let Stmt::Module {
            statements: Some(children),
            ..
        } = statement
        {
            statements.extend(children);
        }
        if let Stmt::Function { body, .. } = statement {
            statements.extend(&body.statements);
        }
        let Stmt::Let {
            pattern,
            initializer,
            ..
        } = statement
        else {
            continue;
        };
        let Some((name, ..)) = pattern.simple_binding() else {
            continue;
        };
        count += 1;
        let expected = expected(name);
        let actual = analysis
            .typeck_results
            .expression_ids_at(initializer.span())
            .iter()
            .filter_map(|id| analysis.typeck_results.expression_type(*id))
            .collect::<Vec<_>>();
        assert!(
            actual.contains(&&expected),
            "{name}: {actual:?}, expected {expected}"
        );
    }
    assert_eq!(count, COLLECTIONS.len());
}

#[test]
fn every_collection_constructor_uses_its_declared_generic_signature() {
    for source in [
        include_str!("fixtures/collection_constructors/inferred.rils"),
        include_str!("fixtures/collection_constructors/contextual.rils"),
        include_str!("fixtures/collection_constructors/explicit.rils"),
        include_str!("fixtures/collection_constructors/aliases.rils"),
    ] {
        assert_initializers(source, |binding| {
            let (_, owner, arity) = COLLECTIONS
                .iter()
                .find(|(name, _, _)| *name == binding)
                .unwrap();
            let mut arguments = vec![Type::I32];
            if *arity == 2 {
                arguments.push(Type::Bool);
            }
            Type::Named {
                name: (*owner).into(),
                arguments,
            }
        });
    }
}

#[test]
fn concrete_alias_constructor_does_not_erase_its_element_constraint() {
    let source = include_str!("fixtures/collection_constructors/alias_mismatch.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("bool")
                && diagnostic.message.contains("i32")),
        "expected a bool/i32 mismatch, found {:?}",
        analysis.diagnostics
    );
    let Stmt::Let { initializer, .. } = &program.statements[1] else {
        panic!("alias constructor binding");
    };
    let expected = Type::Named {
        name: "Vec".into(),
        arguments: vec![Type::I32],
    };
    assert!(
        analysis
            .typeck_results
            .expression_ids_at(initializer.span())
            .iter()
            .any(|id| analysis.typeck_results.expression_type(*id) == Some(&expected))
    );
}

#[test]
fn source_declarations_named_like_collections_keep_their_own_constructor_result() {
    assert_initializers(
        include_str!("fixtures/collection_constructors/shadowed.rils"),
        |_| Type::I32,
    );
}
