use rils_frontend::{Type, analysis::analyze_program, ast::Stmt, lex, parse};

fn analyze_source(source: &str) -> Vec<String> {
    let program = parse(lex(source).unwrap()).unwrap();
    analyze_program(&program)
        .diagnostics
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

#[test]
fn frontend_infers_types_for_dual_owner_and_method_turbofish_calls() {
    let source = include_str!("fixtures/associated_double_turbofish.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );

    let expected = [
        ("a", Type::Tuple(vec![Type::I32, Type::Bool])),
        ("b", Type::Tuple(vec![Type::I32, Type::Char])),
        ("c", Type::Tuple(vec![Type::I32, Type::Char])),
        ("d", Type::Tuple(vec![Type::I32, Type::Bool])),
        ("e", Type::Bool),
        ("f", Type::Tuple(vec![Type::I32, Type::Bool, Type::Char])),
        ("g", Type::Bool),
        (
            "h",
            Type::function(vec![], Type::Tuple(vec![Type::I32, Type::Bool])),
        ),
    ];

    for (binding, expected_ty) in expected {
        let initializer = program
            .statements
            .iter()
            .find_map(|statement| match statement {
                Stmt::Let {
                    pattern,
                    initializer,
                    ..
                } if pattern
                    .simple_binding()
                    .is_some_and(|(name, ..)| name == binding) =>
                {
                    Some(initializer)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing binding `{binding}`"));
        let actual = analysis
            .typeck_results
            .expression_ids_at(initializer.span())
            .iter()
            .find_map(|id| analysis.typeck_results.expression_type(*id));
        assert_eq!(actual, Some(&expected_ty), "binding `{binding}`");
    }
}

#[test]
fn frontend_rejects_invalid_associated_turbofish_arity_and_bounds() {
    let cases = [
        (
            "wrong owner arity",
            r#"
            struct Boxed<T> { value: T }
            impl<T: Default> Boxed<T> {
                fn make<U: Default>() -> (T, U) { (T::default(), U::default()) }
            }
            let _ = Boxed::<i32, bool>::make::<char>();
            "#,
            "type argument",
        ),
        (
            "wrong method arity",
            r#"
            struct Boxed<T> { value: T }
            impl<T: Default> Boxed<T> {
                fn make<U: Default>() -> (T, U) { (T::default(), U::default()) }
            }
            let _ = Boxed::<i32>::make::<bool, char>();
            "#,
            "type argument",
        ),
        (
            "unsatisfied owner bound",
            r#"
            struct NoCopy { label: string }
            struct Boxed<T> { value: T }
            impl<T: Copy> Boxed<T> {
                fn make<U: Default>() -> U { U::default() }
            }
            let _ = Boxed::<NoCopy>::make::<bool>();
            "#,
            "Copy",
        ),
        (
            "unsatisfied method bound",
            r#"
            struct NoDefault { value: i32 }
            struct Boxed<T> { value: T }
            impl<T: Default> Boxed<T> {
                fn make<U: Default>() -> (T, U) { (T::default(), U::default()) }
            }
            let _ = Boxed::<i32>::make::<NoDefault>();
            "#,
            "Default",
        ),
        (
            "owner args on non-generic owner",
            r#"
            struct Plain {}
            impl Plain {
                fn make<U: Default>() -> U { U::default() }
            }
            let _ = Plain::<i32>::make::<bool>();
            "#,
            "type argument",
        ),
        (
            "method args on non-generic method",
            r#"
            struct Boxed<T> { value: T }
            impl<T: Default> Boxed<T> {
                fn plain() -> T { T::default() }
            }
            let _ = Boxed::<i32>::plain::<bool>();
            "#,
            "type argument",
        ),
        (
            "method args on enum variant",
            r#"
            enum Choice<T> { Left(T) }
            let _ = Choice::Left::<i32>(1);
            "#,
            "enum variant",
        ),
    ];

    for (label, source, needle) in cases {
        let diagnostics = analyze_source(source);
        assert!(
            diagnostics.iter().any(|message| message.contains(needle)),
            "case `{label}` expected diagnostic containing `{needle}`, got {diagnostics:?}"
        );
    }
}
