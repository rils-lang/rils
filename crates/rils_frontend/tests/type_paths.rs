use rils_frontend::{
    analysis::{SymbolKind, analyze_program},
    lex, parse,
};

#[test]
fn qualified_type_segments_keep_kind_and_declaration_identity() {
    let source = include_str!("fixtures/type_paths.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for path in ["api::Item", "other::Item", "api::Read"] {
        let start = source.rfind(path).unwrap();
        let (prefix, terminal) = path.split_once("::").unwrap();
        let qualifier = analysis
            .symbols
            .iter()
            .find(|s| s.span.start == start && !s.is_definition)
            .unwrap();
        assert_eq!(qualifier.kind, SymbolKind::Module);
        let item = analysis
            .symbols
            .iter()
            .find(|s| s.span.start == start + prefix.len() + 2 && !s.is_definition)
            .unwrap();
        let declaration = source.find(&format!(
            "pub {} {terminal}",
            if terminal == "Read" {
                "trait"
            } else {
                "struct"
            }
        ));
        assert!(item.definition_span.is_some(), "{path}: {item:?}");
        if prefix == "api" {
            assert_eq!(
                item.definition_span.unwrap().start,
                declaration.unwrap() + if terminal == "Read" { 10 } else { 11 }
            );
        }
    }
    let alias = analysis
        .symbols
        .iter()
        .find(|symbol| {
            !symbol.is_definition && symbol.span.start == source.rfind("self::Local").unwrap() + 6
        })
        .unwrap();
    assert_eq!(
        alias.definition_span.unwrap().start,
        source.find("type Local").unwrap() + 5
    );
}

#[test]
fn modules_cannot_appear_as_terminal_types() {
    let source = include_str!("fixtures/type_path_module.rils");
    let analysis = analyze_program(&parse(lex(source).unwrap()).unwrap());
    assert!(
        analysis
            .diagnostics
            .iter()
            .any(|d| d.message.contains("undefined type or trait `api::nested`")),
        "{:?}",
        analysis.diagnostics
    );
}
