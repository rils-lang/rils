use rils_bytecode::{BytecodeModule, compile};
use rils_frontend::{analysis::analyze_program, ast::Stmt, lex, parse, semantic::ResolvedCall};

#[test]
fn sum_members_keep_their_declared_owner_across_backends() {
    let source = include_str!("fixtures/sum_symbol_identity.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let mut checked = 0;
    for statement in &program.statements {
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
        let owner = if name.starts_with("option_") {
            "Option"
        } else if name.starts_with("result_") {
            "Result"
        } else {
            continue;
        };
        let resolved = analysis
            .typeck_results
            .expression_ids_at(initializer.span())
            .iter()
            .find_map(|id| analysis.typeck_results.resolved_call(*id));
        let Some(ResolvedCall::Native { symbol, .. }) = resolved else {
            panic!("{name}: expected a declared native method, found {resolved:?}");
        };
        assert_eq!(
            rils_builtins::native_member_owner(symbol).unwrap().0.path,
            owner,
            "{name}"
        );
        checked += 1;
    }
    assert_eq!(checked, 10);

    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        rils_runtime::eval_value(source).unwrap(),
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<i32>().unwrap(), 42 * 10);
    }
}

#[test]
fn matching_member_names_cannot_select_an_unrelated_sum_declaration() {
    let source = include_str!("fixtures/unrelated_sum_member.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let Stmt::Expr { expression, .. } = program.statements.last().unwrap() else {
        panic!("expected final member call");
    };
    for id in analysis.typeck_results.expression_ids_at(expression.span()) {
        assert!(
            analysis.typeck_results.resolved_call(*id).is_none(),
            "an unrelated type must not acquire a sum method by name"
        );
    }
    assert!(compile(source).is_err());
    assert!(rils_runtime::eval_value(source).is_err());
}

#[test]
fn former_sum_helper_names_are_regular_user_functions() {
    let source = include_str!("fixtures/sum_helper_user_functions.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        rils_runtime::eval_value(source).unwrap(),
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<i32>().unwrap(), 42);
    }
}
