use rils_frontend::{
    ModuleGraph, ProjectSyntax, SourceDatabase, SourceId, SymbolKind, analyze_project_with_host,
    exports::{ExportTable, collect_exports, public_exports, resolve_export, resolve_reexports},
};
use std::collections::HashMap;

#[test]
fn reexport_boundaries_preserve_private_aliases_and_enum_identity() {
    let (_, modules, syntax) = load(&[("", include_str!("fixtures/reexports/boundaries.rils"))]);
    let analysis = analyze_project_with_host(&syntax, &modules, &rils_host::HostContract::new());
    let (exports, errors) = table(&syntax, &modules, Some(&analysis));
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for (alias, original) in [
        ("calculate", "origin::compute"),
        ("Empty", "origin::Event::Empty"),
        ("Value", "origin::Event::Item"),
        ("Record", "origin::Event::Record"),
    ] {
        let path = original.split("::").map(str::to_owned).collect::<Vec<_>>();
        let original = resolve_export(&exports, &[], &path).unwrap();
        let alias = resolve_export(&exports, &[], &["facade".into(), alias.into()]).unwrap();
        assert_eq!(alias.span, original.span);
        assert_eq!(alias.definition_id, original.definition_id);
        assert!(alias.definition_id.is_some(), "{alias:?}");
        assert_eq!(alias.inferred_type, original.inferred_type);
    }
    assert!(resolve_export(&exports, &[], &["facade".into(), "local".into()]).is_none());
    assert!(resolve_export(&exports, &[], &["api".into(), "LocalEvent".into()]).is_none());

    let public = public_exports(&exports);
    for name in ["calculate", "Event", "Value"] {
        assert!(resolve_export(&public, &[], &["facade".into(), name.into()]).is_some());
    }
    assert!(
        resolve_export(
            &public,
            &[],
            &["facade".into(), "Event".into(), "Item".into()]
        )
        .is_some()
    );
    assert!(resolve_export(&public, &[], &["origin".into(), "compute".into()]).is_none());
    assert!(
        resolve_export(
            &public,
            &[],
            &["origin".into(), "Event".into(), "Item".into()]
        )
        .is_none()
    );
}

#[test]
fn reexport_boundaries_do_not_depend_on_module_collection_order() {
    let mut sources = SourceDatabase::default();
    let root = sources.set_source(
        "root",
        include_str!("fixtures/reexports/module_visibility.rils"),
    );
    let origin = sources.set_source("origin", include_str!("fixtures/reexports/origin.rils"));
    let units = [
        (Vec::new(), sources.parse(root).unwrap()),
        (vec!["origin".into()], sources.parse(origin).unwrap()),
    ];
    for order in [[0, 1], [1, 0]] {
        let mut exports = ExportTable::new();
        for index in order {
            let (path, program) = &units[index];
            collect_exports(program, path, None, &mut exports);
        }
        let errors = resolve_reexports(
            &mut exports,
            units
                .iter()
                .map(|(path, program)| (path.as_slice(), program)),
        );
        assert!(errors.is_empty(), "{order:?}: {errors:?}");
        let public = public_exports(&exports);
        assert!(resolve_export(&public, &[], &["exported".into()]).is_some());
        assert!(resolve_export(&public, &[], &["origin".into(), "compute".into()]).is_none());
    }
}

#[test]
fn reexport_boundaries_do_not_publish_private_declarations() {
    let (_, modules, syntax) = load(&[(
        "",
        include_str!("fixtures/reexports/private_boundaries.rils"),
    )]);
    let (exports, errors) = table(&syntax, &modules, None);
    for name in ["local", "Secret", "Hidden::Item", "inaccessible"] {
        assert!(
            errors.iter().any(|error| error.message.contains(name)),
            "{name}: {errors:?}"
        );
    }
    for name in ["leaked", "LeakedType", "LeakedVariant"] {
        assert!(resolve_export(&exports, &[], &["origin".into(), name.into()]).is_none());
    }
}

fn load(files: &[(&str, &str)]) -> (SourceDatabase, ModuleGraph, ProjectSyntax) {
    let mut sources = SourceDatabase::default();
    let mut modules = ModuleGraph::default();
    let mut syntax = ProjectSyntax::default();
    for (name, source) in files {
        let id = sources.set_source(*name, *source);
        let module = modules.register(name, id);
        syntax.insert_module(module, sources.parse(id).unwrap());
    }
    (sources, modules, syntax)
}

fn table(
    syntax: &ProjectSyntax,
    modules: &ModuleGraph,
    analysis: Option<&rils_frontend::analysis::DocumentAnalysis>,
) -> (
    ExportTable,
    Vec<rils_frontend::analysis::AnalysisDiagnostic>,
) {
    let units = syntax
        .modules()
        .map(|(id, program)| {
            (
                modules
                    .module(id)
                    .unwrap()
                    .path
                    .split("::")
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
                program,
            )
        })
        .collect::<Vec<_>>();
    let mut exports = HashMap::new();
    for (path, program) in &units {
        collect_exports(program, path, analysis, &mut exports);
    }
    let diagnostics = resolve_reexports(
        &mut exports,
        units
            .iter()
            .map(|(path, program)| (path.as_slice(), *program)),
    );
    (exports, diagnostics)
}

#[test]
fn reexports_preserve_original_identity_signature_fields_and_module_aliases() {
    let (_, modules, syntax) = load(&[
        ("main", include_str!("fixtures/reexports/main.rils")),
        ("api", include_str!("fixtures/reexports/api.rils")),
        ("relay", include_str!("fixtures/reexports/relay.rils")),
        ("origin", include_str!("fixtures/reexports/origin.rils")),
    ]);
    let analysis = analyze_project_with_host(&syntax, &modules, &rils_host::HostContract::new());
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let (exports, errors) = table(&syntax, &modules, Some(&analysis));
    assert!(errors.is_empty(), "{errors:?}");
    let original = resolve_export(&exports, &[], &["origin".into(), "compute".into()]).unwrap();
    for path in [vec!["api", "calculate"], vec!["api", "original", "compute"]] {
        let path = path.into_iter().map(str::to_owned).collect::<Vec<_>>();
        let alias = resolve_export(&exports, &[], &path).unwrap();
        assert_eq!(alias.span, original.span);
        assert_eq!(alias.definition_id, original.definition_id);
        assert!(alias.definition_id.is_some());
        assert_eq!(alias.inferred_type, original.inferred_type);
    }
    let data = resolve_export(&exports, &[], &["api".into(), "Data".into()]).unwrap();
    assert_eq!(data.fields.len(), 1);
    assert_eq!(data.fields[0].name, "value");
    assert_eq!(
        resolve_export(&exports, &[], &["api".into(), "Label".into()])
            .unwrap()
            .kind,
        SymbolKind::Trait
    );
    let main = modules.module_by_path("main").unwrap().source.unwrap();
    let call = analysis
        .symbols
        .iter()
        .find(|symbol| {
            symbol.span.source == main && symbol.name == "calculate" && !symbol.is_definition
        })
        .unwrap();
    assert_eq!(call.definition_id, original.definition_id);
    let generic = analysis
        .symbols
        .iter()
        .find(|symbol| {
            symbol.span.source == main
                && symbol.is_definition
                && symbol.name == "Data"
                && symbol.definition_span == Some(symbol.span)
        })
        .unwrap();
    let parameter_type = analysis
        .symbols
        .iter()
        .find(|symbol| {
            symbol.span.source == main
                && !symbol.is_definition
                && symbol.name == "Data"
                && symbol.span.start
                    == include_str!("fixtures/reexports/main.rils")
                        .find("value: Data")
                        .unwrap()
                        + "value: ".len()
        })
        .unwrap();
    assert_eq!(parameter_type.definition_id, generic.symbol_id);
}

#[test]
fn cyclic_private_and_ambiguous_reexports_report_the_import_source() {
    let (_, modules, syntax) = load(&[
        ("cycle_a", include_str!("fixtures/reexports/cycle_a.rils")),
        ("cycle_b", include_str!("fixtures/reexports/cycle_b.rils")),
        ("conflict", include_str!("fixtures/reexports/conflict.rils")),
        ("private", include_str!("fixtures/reexports/private.rils")),
        ("origin", include_str!("fixtures/reexports/origin.rils")),
        ("other", include_str!("fixtures/reexports/other.rils")),
    ]);
    let (exports, errors) = table(&syntax, &modules, None);
    for name in ["cycle_a", "cycle_b", "conflict", "private"] {
        let source = modules.module_by_path(name).unwrap().source.unwrap();
        assert_ne!(source, SourceId::UNKNOWN);
        assert!(
            errors.iter().any(|error| error.span.source == source),
            "{name}: {errors:?}"
        );
    }
    assert!(resolve_export(&exports, &[], &["conflict".into(), "compute".into()]).is_none());
    assert!(resolve_export(&exports, &[], &["private".into(), "hidden".into()]).is_none());
}
