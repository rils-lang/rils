use rils_frontend::{
    ModuleGraph, ProjectSyntax, SourceDatabase, analyze_project_with_host_declarations,
};
use std::collections::{HashMap, HashSet};

#[test]
fn contracts_resolve_each_signature_in_its_defining_module() {
    for reverse in [false, true] {
        for (application, expected) in [
            (
                include_str!("fixtures/trait_identity/missing_parent.rils"),
                Some("must implement supertrait `api::Parent`"),
            ),
            (include_str!("fixtures/trait_identity/valid.rils"), None),
            (
                include_str!("fixtures/trait_identity/wrong_type.rils"),
                Some("does not match its trait signature"),
            ),
            (
                include_str!("fixtures/trait_identity/missing.rils"),
                Some("missing method `read`"),
            ),
            (
                include_str!("fixtures/trait_identity/duplicate.rils"),
                Some("already implemented"),
            ),
        ] {
            let mut inputs = vec![
                ("api", include_str!("fixtures/trait_identity/api.rils")),
                (
                    "bridge",
                    include_str!("fixtures/trait_identity/bridge.rils"),
                ),
                ("app", application),
            ];
            if reverse {
                inputs.reverse();
            }
            let mut sources = SourceDatabase::default();
            let mut modules = ModuleGraph::default();
            let mut syntax = ProjectSyntax::default();
            let mut app_source = None;
            for (name, source) in inputs {
                let id = sources.set_source(format!("{name}.rils"), source);
                if name == "app" {
                    app_source = Some(id);
                }
                let module = modules.register(name, id);
                syntax.insert_module(module, sources.parse(id).unwrap());
            }
            let analysis = analyze_project_with_host_declarations(
                &syntax,
                &modules,
                &HashMap::new(),
                &HashSet::new(),
            );
            if let Some(expected) = expected {
                let diagnostic = analysis
                    .diagnostics
                    .iter()
                    .find(|diagnostic| diagnostic.message.contains(expected))
                    .unwrap_or_else(|| panic!("{:#?}", analysis.diagnostics));
                assert_eq!(diagnostic.span.source, app_source.unwrap());
                assert!(
                    application[diagnostic.span.start..diagnostic.span.end].contains(
                        if expected.contains("signature") {
                            "fn read"
                        } else {
                            "impl"
                        }
                    )
                );
                assert_eq!(
                    analysis.verified_trait_impls.len(),
                    usize::from(
                        expected == "already implemented" || expected.contains("supertrait")
                    )
                );
            } else {
                assert!(
                    analysis.diagnostics.is_empty(),
                    "{:#?}",
                    analysis.diagnostics
                );
                assert_eq!(analysis.verified_trait_impls.len(), 1);
            }
        }
    }
}

#[test]
fn user_traits_with_builtin_names_keep_their_own_contracts() {
    let program = rils_frontend::parse(
        rils_frontend::lex(include_str!("fixtures/trait_identity/builtin_shadow.rils")).unwrap(),
    )
    .unwrap();
    let analysis = rils_frontend::analysis::analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    assert_eq!(analysis.verified_trait_impls.len(), 2);
}
