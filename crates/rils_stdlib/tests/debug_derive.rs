use rils_syntax::{
    ParseError, Type,
    ast::{Program, Stmt},
};

fn parse(source: &str) -> Result<Program, ParseError> {
    rils_syntax::parser::parse_with_native_macros_and_derives(
        rils_syntax::lex(source).unwrap(),
        &[],
        rils_stdlib::NATIVE_DERIVES,
        rils_syntax::ParseCapabilities::USER,
    )
}

#[test]
fn registered_debug_preserves_scope_and_generic_field_requirements() {
    let program = parse(include_str!("fixtures/debug_derive/valid.rils")).unwrap();
    let mut generic_impls = 0;
    for statement in &program.statements {
        if let Stmt::Impl {
            trait_name: Some(name),
            generic_parameters,
            methods,
            ..
        } = statement
            && name == "core::fmt::Debug"
            && !generic_parameters.is_empty()
        {
            generic_impls += 1;
            assert_eq!(generic_parameters.len(), 1);
            assert_eq!(
                generic_parameters[0].bounds,
                [Type::named("core::fmt::Debug")]
            );
            assert_eq!(methods[0].name, "fmt");
        }
    }
    assert_eq!(generic_impls, 2);
    let Stmt::Module {
        statements: Some(nested),
        ..
    } = program.statements.last().unwrap()
    else {
        panic!("expected nested module")
    };
    assert_eq!(
        nested
            .iter()
            .filter(|statement| matches!(statement, Stmt::Impl { .. }))
            .count(),
        2
    );
}

#[test]
fn registered_debug_rejects_explicit_unshadowed_duplicate_impl() {
    let source = include_str!("fixtures/debug_derive/duplicate.rils");
    let error = parse(source).unwrap_err();
    assert!(
        error.message.contains("cannot both derive Debug"),
        "{error:?}"
    );
    assert!(
        source[error.span.start..error.span.end].contains("enum Choice"),
        "{error:?}"
    );
}

#[test]
fn registered_debug_allows_shadowed_local_debug_impl_at_parse_time() {
    let source = r#"
        mod domain {
            trait Debug {}
            #[derive(Debug)]
            struct Item { value: i32 }
            impl Debug for Item {}
        }
    "#;
    assert!(parse(source).is_ok());
}
