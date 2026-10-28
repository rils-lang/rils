use super::*;

#[test]
fn source_keeps_impl_and_method_bounds_without_leaking_backends() {
    let module = syn::parse_str(include_str!("../fixtures/method_requirements.rs")).unwrap();
    let definition = Definition::parse(syn::parse_quote!(core::fixture), module).unwrap();
    let source = definition.source().unwrap();
    assert!(
        !source.contains("State") && !source.contains("Backend"),
        "{source}"
    );
    let program =
        rils_syntax::parser::parse_builtin_declarations(rils_syntax::lex(&source).unwrap())
            .unwrap();
    let mut found = 0;
    for statement in program.statements {
        let rils_syntax::ast::Stmt::Impl {
            generic_parameters,
            methods,
            ..
        } = statement
        else {
            continue;
        };
        for method in methods {
            let bounds = generic_parameters[0]
                .bounds
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            match method.name.as_str() {
                "unconstrained" => assert!(bounds.is_empty()),
                "duplicate" => assert_eq!(bounds, ["Copy"]),
                "constrained" => {
                    assert_eq!(bounds, ["Eq", "Clone"]);
                    assert_eq!(
                        method.generic_parameters[0].bounds,
                        [rils_syntax::Type::named("Copy")]
                    );
                }
                _ => panic!("unexpected method"),
            }
            found += 1;
        }
    }
    assert_eq!(found, 3);
}

#[test]
fn malformed_or_backend_leaking_language_requirements_fail_at_declaration() {
    let fixture = include_str!("../fixtures/method_requirements.rs");
    for replacement in [
        "Unknown: Copy",
        "State: Copy",
        "E: Trait<State>",
        "E: ?Copy",
        "Vec<E>: Copy",
        "",
    ] {
        let source = fixture.replace("rils_where(E: Copy)", &format!("rils_where({replacement})"));
        let module = syn::parse_str(&source).unwrap();
        assert!(
            Definition::parse(syn::parse_quote!(core::fixture), module).is_err(),
            "{replacement}"
        );
    }
}
