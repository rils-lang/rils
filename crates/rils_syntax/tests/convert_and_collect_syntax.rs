use rils_syntax::{
    ast::{Expr, Stmt},
    lex, parse,
    types::Type,
};

#[test]
fn parses_associated_type_equality_bounds_across_declarations() {
    let source = r#"
        fn drain<T, I: IntoIterator<Item = T>, B: FromIterator<T>>(iter: I) -> B {
            B::from_iter(iter)
        }
        struct Pipe<I: Iterator<Item = i32>> {
            iter: I,
        }
        trait Collector<A> {
            fn collect_from<I: core::iter::IntoIterator<Item = A>>(iter: I) -> Self;
        }
        impl<T> Collector<T> for Vec<T> {
            fn collect_from<I: core::iter::IntoIterator<Item = T>>(iter: I) -> Self {
                Vec::from_iter(iter)
            }
        }
    "#;
    let program = parse(lex(source).unwrap()).unwrap();
    let Stmt::Function {
        generic_parameters, ..
    } = &program.statements[0]
    else {
        panic!("expected function");
    };
    assert_eq!(
        generic_parameters[1].bounds,
        vec![Type::ConstrainedTrait {
            name: "IntoIterator".into(),
            arguments: Vec::new(),
            bindings: vec![("Item".into(), Type::Variable("T".into()))],
        }]
    );
    let Stmt::Struct {
        generic_parameters, ..
    } = &program.statements[1]
    else {
        panic!("expected struct");
    };
    assert_eq!(
        generic_parameters[0].bounds,
        vec![Type::ConstrainedTrait {
            name: "Iterator".into(),
            arguments: Vec::new(),
            bindings: vec![("Item".into(), Type::I32)],
        }]
    );
    assert_eq!(
        generic_parameters[0].bounds[0].to_string(),
        "Iterator<Item = i32>"
    );
}

#[test]
fn parses_method_turbofish_and_chained_calls() {
    let source = r#"
        fn inc(x: i32) -> i32 { x + 1 }
        fn run() {
            let a = (0..5).collect::<Vec<i64>>();
            let b = [1, 2, 3].into_iter().map(inc).collect::<HashSet<i32>>();
            let c = a.into_iter().enumerate().collect::<BTreeMap<usize, i64>>();
        }
    "#;
    let program = parse(lex(source).unwrap()).unwrap();
    let Stmt::Function { body, .. } = &program.statements[1] else {
        panic!("expected function");
    };
    let Stmt::Let { initializer, .. } = &body.statements[0] else {
        panic!("expected let");
    };
    let Expr::Call { callee, .. } = initializer else {
        panic!("expected call");
    };
    let Expr::Member {
        name, arguments, ..
    } = callee.as_ref()
    else {
        panic!("expected member callee");
    };
    assert_eq!(name, "collect");
    assert_eq!(
        arguments,
        &vec![Type::Named {
            name: "Vec".into(),
            arguments: vec![Type::Integer(rils_syntax::types::IntegerType::I64)],
        }]
    );
}

#[test]
fn rejects_malformed_associated_bindings_and_method_turbofish() {
    for invalid in [
        "fn f<I: IntoIterator<Item = >>(x: I) {}",
        "fn f<I: IntoIterator<= i32>>(x: I) {}",
        "fn f() { let x = (0..3).collect::<>(); }",
        "fn f() { let x = (0..3).collect::<Vec<i32>; }",
    ] {
        assert!(
            parse(lex(invalid).unwrap()).is_err(),
            "expected parse error for: {invalid}"
        );
    }
}
