use super::*;

#[test]
fn constructor_signature_help_uses_shared_declarations_for_paths_and_aliases() {
    let text = include_str!("../fixtures/sum_constructor_signatures.rils");
    let program = rils_frontend::parse(rils_frontend::lex(text).unwrap()).unwrap();
    let analysis = rils_frontend::analysis::analyze_program(&program);
    for (call, name) in [
        ("core::result::Ok(", "Ok"),
        ("success(", "Ok"),
        ("failure(", "Err"),
        ("present(", "Some"),
    ] {
        let open = text.find(call).unwrap() + call.len() - 1;
        let (actual_name, signature) =
            semantic_signature_at_call(&analysis, rils_frontend::SourceId::UNKNOWN, text, open)
                .unwrap();
        assert_eq!(actual_name, name);
        assert_eq!(
            signature.as_type(),
            rils_frontend::standard_library::standard_variant_type(name).unwrap()
        );
    }
}

#[test]
fn clone_signature_comes_from_the_trait_declaration() {
    let text = include_str!("../fixtures/structural_clone_signature.rils");
    let program = rils_frontend::parse(rils_frontend::lex(text).unwrap()).unwrap();
    let analysis = rils_frontend::analysis::analyze_program(&program);
    let open = text.find("clone(").unwrap() + "clone".len();
    let (name, signature) =
        semantic_signature_at_call(&analysis, rils_frontend::SourceId::UNKNOWN, text, open)
            .unwrap();
    assert_eq!(name, "clone");
    assert_eq!(
        signature.as_type(),
        rils_frontend::Type::function(vec![], rils_frontend::Type::String)
    );
}

#[test]
fn finds_nested_active_call_and_argument() {
    let text = "outer(1, inner(2, 3";
    assert_eq!(
        call_context(text, text.len()),
        Some(CallContext {
            open: 14,
            argument: 1,
            has_semicolon: false,
            callee: Some((9, 14)),
            is_macro: false,
        })
    );
}

#[test]
fn ignores_commas_inside_nested_calls() {
    let text = "outer(inner(1, 2), 3";
    assert_eq!(
        call_context(text, text.len()),
        Some(CallContext {
            open: 5,
            argument: 1,
            has_semicolon: false,
            callee: Some((0, 5)),
            is_macro: false,
        })
    );
}

#[test]
fn ignores_commas_inside_collection_arguments() {
    let text = "outer([1, 2], (3, 4), ";
    assert_eq!(
        call_context(text, text.len()),
        Some(CallContext {
            open: 5,
            argument: 2,
            has_semicolon: false,
            callee: Some((0, 5)),
            is_macro: false,
        })
    );
}

#[test]
fn detects_macro_call_context_and_argument_index() {
    let text = "format!(\"x = {}\", 1";
    assert_eq!(
        call_context(text, text.len()),
        Some(CallContext {
            open: 7,
            argument: 1,
            has_semicolon: false,
            callee: Some((0, 6)),
            is_macro: true,
        })
    );
}

#[test]
fn detects_bracket_and_brace_macro_call_contexts() {
    let vec_list = "vec![1, 2";
    assert_eq!(
        call_context(vec_list, vec_list.len()),
        Some(CallContext {
            open: 4,
            argument: 1,
            has_semicolon: false,
            callee: Some((0, 3)),
            is_macro: true,
        })
    );

    let vec_repeat = "vec![0; 4";
    assert_eq!(
        call_context(vec_repeat, vec_repeat.len()),
        Some(CallContext {
            open: 4,
            argument: 0,
            has_semicolon: true,
            callee: Some((0, 3)),
            is_macro: true,
        })
    );

    let brace_macro = "assert_eq!{1, 2";
    assert_eq!(
        call_context(brace_macro, brace_macro.len()),
        Some(CallContext {
            open: 10,
            argument: 1,
            has_semicolon: false,
            callee: Some((0, 9)),
            is_macro: true,
        })
    );
}
