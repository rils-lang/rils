use std::collections::HashMap;

use rils_frontend::{
    ModuleGraph, ProjectSyntax, SourceDatabase, SourceId, Span,
    analysis::{DiagnosticSeverity, DocumentAnalysis, analyze_with_source_id},
    analyze_project_with_host, analyze_with_host_and_source_id_and_external_exports,
};
use rils_host::HostContract;

const SOURCE: &str = include_str!("fixtures/ownership_diagnostics.rils");

fn expected_spans(source: SourceId) -> Vec<Span> {
    ["first", "second", "item"]
        .into_iter()
        .map(|name| {
            let start = SOURCE.rfind(name).unwrap();
            Span::in_source(source, start, start + name.len())
        })
        .collect()
}

fn assert_categories(analysis: &DocumentAnalysis, units: usize) {
    assert_eq!(
        analysis.ownership_diagnostics.len(),
        3 * units,
        "{:?}",
        analysis.diagnostics
    );
    assert_eq!(
        analysis.generic_ownership_diagnostics.len(),
        units,
        "{:?}",
        analysis.diagnostics
    );
    for diagnostic in &analysis.generic_ownership_diagnostics {
        assert_eq!(diagnostic.message, "use of moved value `item`");
        assert!(analysis.ownership_diagnostics.contains(diagnostic));
    }
    for diagnostic in &analysis.ownership_diagnostics {
        assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);
        assert_eq!(
            analysis
                .diagnostics
                .iter()
                .filter(|other| *other == diagnostic)
                .count(),
            1,
            "ownership classification must not duplicate the public diagnostic: {diagnostic:?}"
        );
    }
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| {
            diagnostic.message.contains("function result expects `i32`")
                && !analysis.ownership_diagnostics.contains(diagnostic)
        }),
        "ordinary type errors must stay outside the ownership category: {:?}",
        analysis.diagnostics
    );
    for (index, diagnostic) in analysis.diagnostics.iter().enumerate() {
        assert!(
            !analysis.diagnostics[..index].contains(diagnostic),
            "duplicate public diagnostic: {diagnostic:?}"
        );
    }
}

#[test]
fn ownership_categories_include_ordinary_errors_and_preserve_the_generic_subset() {
    let source = SourceId::new(17);
    for analysis in [
        analyze_with_source_id(SOURCE, source, &HashMap::new()).unwrap(),
        analyze_with_host_and_source_id_and_external_exports(
            SOURCE,
            source,
            &HostContract::new(),
            &HashMap::new(),
        )
        .unwrap(),
    ] {
        assert_categories(&analysis, 1);
        assert_eq!(
            analysis
                .ownership_diagnostics
                .iter()
                .map(|diagnostic| diagnostic.span)
                .collect::<Vec<_>>(),
            expected_spans(source),
        );
    }
}

#[test]
fn ownership_categories_merge_project_sources_without_losing_spans_or_order() {
    let mut sources = SourceDatabase::default();
    // Identical offsets/messages in different files must not be deduplicated.
    let first = sources.set_source("src/first.rils", SOURCE);
    let second = sources.set_source("src/second.rils", SOURCE);
    assert!(first < second);
    for order in [[second, first], [first, second]] {
        let mut modules = ModuleGraph::default();
        let mut syntax = ProjectSyntax::default();
        for source in order {
            let name = if source == first { "first" } else { "second" };
            let module = modules.register(name, source);
            syntax.insert_module(module, sources.parse(source).unwrap());
        }
        let analysis = analyze_project_with_host(&syntax, &modules, &HostContract::new());
        assert_categories(&analysis, 2);
        let expected = expected_spans(first)
            .into_iter()
            .chain(expected_spans(second))
            .collect::<Vec<_>>();
        assert_eq!(
            analysis
                .ownership_diagnostics
                .iter()
                .map(|diagnostic| diagnostic.span)
                .collect::<Vec<_>>(),
            expected,
        );
        assert!(analysis.diagnostics.windows(2).all(|pair| {
            let key = |span: Span| (span.source, span.start, span.end);
            key(pair[0].span) <= key(pair[1].span)
        }));
    }
}
