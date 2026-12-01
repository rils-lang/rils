use std::collections::HashMap;

use rils_frontend::{Type, analysis::analyze_program, check_shared_projection, lex, parse};

#[test]
fn deferred_projection_retains_source_body_and_expression_identity() {
    let source = include_str!("fixtures/shared_reference_extraction/generic_projection.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );

    let function = analysis
        .def_map
        .definitions()
        .find(|item| item.name == "read")
        .unwrap();
    let body = analysis.def_map.body(function.id).unwrap();
    let constraints = &analysis.generic_shared_projections[&body];
    assert_eq!(constraints.len(), 1);
    let projection = &constraints[0];
    assert!(
        analysis
            .typeck_results
            .expression_type(projection.expression)
            .is_some()
    );
    assert_eq!(
        &source[projection.span.start..projection.span.end],
        "input.0"
    );

    let declarations =
        rils_frontend::semantic::DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let mut bindings = HashMap::from([("T".to_owned(), Type::I32)]);
    assert!(check_shared_projection(&declarations, projection, &bindings).is_none());
    bindings.insert(
        "T".to_owned(),
        Type::Reference {
            mutable: true,
            inner: Box::new(Type::I32),
        },
    );
    let diagnostic = check_shared_projection(&declarations, projection, &bindings).unwrap();
    assert_eq!(diagnostic.span, projection.span);
    assert!(
        diagnostic
            .message
            .contains("cannot extract a mutable reference")
    );
}
