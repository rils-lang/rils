use super::*;
use crate::{CompilationSession, ParseCapabilities, ProjectId, analysis::ANALYZED_SOURCES};
use rils_host::HostContract;

const MAIN: &str = include_str!("../../../../examples/base64/src/main.rils");
const CODEC: &str = include_str!("../../../../examples/base64/src/codec.rils");
const VECTORS: &str = include_str!("../../../../examples/base64/src/vectors.rils");

fn install(
    session: &mut CompilationSession,
    project: ProjectId,
    name: &str,
    text: &str,
) -> SourceId {
    let source = session.sources_mut().set_source(name, text);
    let module = session.project_mut(project).unwrap().register(name, source);
    let program = session.sources().parse(source).unwrap();
    session
        .project_syntax_mut(project)
        .unwrap()
        .insert_module(module, program);
    source
}

fn edit(session: &mut CompilationSession, project: ProjectId, source: SourceId, text: &str) {
    let module = session
        .project(project)
        .unwrap()
        .module(source)
        .unwrap()
        .clone();
    assert!(
        session
            .update_editor_source(source, module.path, text.into(), ParseCapabilities::USER)
            .is_none()
    );
    let program = session.sources().parse(source).unwrap();
    session
        .project_syntax_mut(project)
        .unwrap()
        .insert_module(module.id, program);
}

#[test]
fn valid_base64_body_edits_only_run_module_passes_for_the_changed_source() {
    let mut session = CompilationSession::default();
    let project = session.register_project("base64");
    let host = HostContract::new();
    let codec = install(&mut session, project, "codec", CODEC);
    let main = install(&mut session, project, "main", MAIN);
    let vectors = install(&mut session, project, "vectors", VECTORS);
    ANALYZED_SOURCES.take();
    session.analyze_project_cached(project, &host).unwrap();
    let initial = ANALYZED_SOURCES.take();
    for id in [codec, main, vectors] {
        assert_eq!(initial.iter().filter(|source| **source == id).count(), 2);
    }
    let literal = MAIN.replace("251u8", "252u8");
    for text in [&literal, &literal.replace("data_url", "attachment_codec")] {
        edit(&mut session, project, main, text);
        let updated = session.analyze_project_cached(project, &host).unwrap();
        assert_eq!(ANALYZED_SOURCES.take(), [main, main]);
        let syntax = session.project_syntax(project).unwrap();
        let index = session.project(project).unwrap();
        let fresh = project_snapshot_with_host(
            syntax,
            index.module_graph(),
            &host,
            &Default::default(),
            None,
            None,
        );
        for id in [codec, main, vectors] {
            let actual = updated.document(id).unwrap();
            let expected = fresh.document(id).unwrap();
            assert_eq!(actual.diagnostics, expected.diagnostics);
            assert_eq!(actual.symbols, expected.symbols);
            assert_eq!(actual.inlay_hints, expected.inlay_hints);
            assert_eq!(actual.source_revisions, expected.source_revisions);
            assert_eq!(actual.typeck_results, expected.typeck_results);
        }
        ANALYZED_SOURCES.take();
    }
    for text in [
        format!("\n{CODEC}"),
        CODEC.replace("fn standard()", "fn standard(input: bool)"),
    ] {
        edit(&mut session, project, codec, &text);
        session.analyze_project_cached(project, &host).unwrap();
        let rechecked = ANALYZED_SOURCES.take();
        assert!(
            rechecked.contains(&main),
            "dependent retained stale declaration: {rechecked:?}"
        );
    }
}

#[test]
fn impl_method_body_edits_only_rerun_the_changed_source() {
    let mut session = CompilationSession::default();
    let project = session.register_project("impl_cache");
    let host = HostContract::new();
    let models_src = "\
pub struct Meter { pub count: i32 }
impl Meter {
    fn doubled(&self) -> i32 {
        self.count * 2
    }
}
pub fn measure(x: i32) -> i32 {
    let m = Meter { count: x };
    m.doubled()
}
";
    let app_src = "\
use crate::models::measure;
pub fn run() -> i32 { measure(7) }
";
    let models = install(&mut session, project, "models", models_src);
    let _app = install(&mut session, project, "app", app_src);
    ANALYZED_SOURCES.take();
    session.analyze_project_cached(project, &host).unwrap();
    ANALYZED_SOURCES.take();

    // Edit only the impl method body (preserving spans of subsequent declarations).
    let edited = models_src.replace("self.count * 2", "self.count * 3");
    edit(&mut session, project, models, &edited);
    session.analyze_project_cached(project, &host).unwrap();
    assert_eq!(ANALYZED_SOURCES.take(), [models, models]);
}
