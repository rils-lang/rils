use rils_frontend::{SourceId, analysis::analyze_program, lex, lex_with_source_id, parse};

#[test]
fn same_named_aliases_keep_definition_and_reference_details() {
    let source = include_str!("fixtures/scoped_alias_details.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let definitions = analysis
        .symbols
        .iter()
        .filter(|symbol| symbol.is_definition && symbol.name == "Entry")
        .map(|symbol| symbol.detail.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(
        definitions,
        [
            Some("type Entry<T> = Vec<T>"),
            Some("pub type Entry = bool")
        ]
    );
    for detail in ["type Entry<i32> = Vec<i32>", "type Entry = bool"] {
        assert!(
            analysis
                .symbols
                .iter()
                .any(|symbol| !symbol.is_definition && symbol.detail.as_deref() == Some(detail)),
            "missing {detail}: {:?}",
            analysis.symbols
        );
    }
    let inner_definition = analysis
        .symbols
        .iter()
        .find(|symbol| {
            symbol.is_definition && symbol.detail.as_deref() == Some("pub type Entry = bool")
        })
        .unwrap();
    for symbol in analysis.symbols.iter().filter(|symbol| {
        !symbol.is_definition
            && symbol.name == "Entry"
            && symbol.span.start > inner_definition.span.end
            && symbol.span.start < source.find("let outer").unwrap()
    }) {
        assert_eq!(symbol.definition_span, Some(inner_definition.span));
        assert_eq!(symbol.definition_id, inner_definition.symbol_id);
        assert_eq!(symbol.detail.as_deref(), Some("type Entry = bool"));
    }
}

#[test]
fn root_imports_remain_visible_with_a_file_source_identity() {
    let source = include_str!("fixtures/scoped_alias_source.rils");
    let source_id = SourceId(42);
    let program = parse(lex_with_source_id(source, source_id).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let imported = analysis
        .visible_names(source_id, source.find("Result").unwrap())
        .into_iter()
        .find(|name| name.name == "Error");
    assert!(imported.is_some());
}
