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

#[test]
fn signature_and_new_declaration_edits_skip_unrelated_sibling_modules() {
    let mut session = CompilationSession::default();
    let project = session.register_project("dep_graph_cache");
    let host = HostContract::new();
    let mod_a_src = "pub fn alpha(x: i32) -> i32 { x + 1 }\n";
    let mod_b_src = "pub fn beta(y: i32) -> i32 { y * 2 }\n";
    let app_src = "use crate::mod_a::alpha;\nuse crate::mod_b::beta;\npub fn run() -> i32 { alpha(1) + beta(2) }\n";
    let mod_a = install(&mut session, project, "mod_a", mod_a_src);
    let mod_b = install(&mut session, project, "mod_b", mod_b_src);
    let app = install(&mut session, project, "app", app_src);

    ANALYZED_SOURCES.take();
    session.analyze_project_cached(project, &host).unwrap();
    ANALYZED_SOURCES.take();

    // Add a brand-new function and shift spans in `mod_a`: `mod_a` and `app` must re-analyze,
    // while unrelated sibling `mod_b` MUST remain cached.
    let mod_a_v2 =
        "\npub fn helper() -> i32 { 10 }\npub fn alpha(x: i32) -> i32 { x + helper() }\n";
    edit(&mut session, project, mod_a, mod_a_v2);
    let updated = session.analyze_project_cached(project, &host).unwrap();
    let reanalyzed = ANALYZED_SOURCES.take();
    assert!(
        reanalyzed.contains(&mod_a),
        "mod_a should re-analyze: {reanalyzed:?}"
    );
    assert!(
        reanalyzed.contains(&app),
        "app imports mod_a and should re-analyze: {reanalyzed:?}"
    );
    assert!(
        !reanalyzed.contains(&mod_b),
        "unrelated sibling mod_b should stay cached: {reanalyzed:?}"
    );
    assert!(updated.analysis().first_error().is_none());

    // Change signature of `mod_a::alpha` (breaks `app`, still unrelated to `mod_b`).
    let mod_a_v3 = "pub fn alpha(x: i32, y: i32) -> i32 { x + y }\n";
    edit(&mut session, project, mod_a, mod_a_v3);
    let broken = session.analyze_project_cached(project, &host).unwrap();
    let reanalyzed = ANALYZED_SOURCES.take();
    assert!(reanalyzed.contains(&mod_a));
    assert!(reanalyzed.contains(&app));
    assert!(
        !reanalyzed.contains(&mod_b),
        "unrelated sibling mod_b should stay cached on mod_a signature change: {reanalyzed:?}"
    );
    assert!(broken.analysis().first_error().is_some());
}

#[test]
fn consumer_edits_with_local_impls_preserve_dependency_cache() {
    let mut session = CompilationSession::default();
    let project = session.register_project("local_impl_cache");
    let host = HostContract::new();
    let color_src = "\
pub struct Styled { pub text: string }
impl Styled {
    pub fn render(&self) -> string {
        self.text.clone()
    }
}
pub fn red(text: string) -> Styled {
    Styled { text: text }
}
";
    let app_src = "\
use crate::color::red;
struct Config { query: string }
impl Config {
    fn tag(&self) -> string {
        self.query.clone()
    }
}
impl core::fmt::Display for Config {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> Result<(), core::fmt::FormatError> {
        f.write_str(&self.query)
    }
}
trait Accent {
    fn accent(&self) -> string;
}
impl Accent for &str {
    fn accent(&self) -> string {
        self.to_string()
    }
}
pub fn run() -> string {
    let cfg = Config { query: \"hi\".to_string() };
    red(cfg.tag()).render()
}
";
    let color = install(&mut session, project, "color", color_src);
    let app = install(&mut session, project, "app", app_src);

    ANALYZED_SOURCES.take();
    let initial = session.analyze_project_cached(project, &host).unwrap();
    assert_eq!(initial.analysis().first_error(), None);
    ANALYZED_SOURCES.take();

    // Shifting spans with leading newlines, adding a helper function, and editing a local `impl`
    // in consumer `app` (even when `app` also contains an unchanged trait + foreign-target impl)
    // must only re-analyze `app`, keeping dependency `color` 100% cached.
    let app_v2 = format!(
        "\n\nfn helper() -> i32 {{ 1 }}\n{}",
        app_src.replace("self.query.clone()", "self.query.clone() + \"!\"")
    );
    edit(&mut session, project, app, &app_v2);
    let updated = session.analyze_project_cached(project, &host).unwrap();
    let reanalyzed = ANALYZED_SOURCES.take();
    assert_eq!(reanalyzed, [app, app]);
    assert_eq!(updated.analysis().first_error(), None);

    // Adding a method to `impl Config` (still targeting local `Config`) also keeps `color` cached.
    let app_v3 = app_v2.replace(
        "fn tag(&self) -> string {",
        "fn len(&self) -> usize { self.query.len() }\n    fn tag(&self) -> string {",
    );
    edit(&mut session, project, app, &app_v3);
    let updated = session.analyze_project_cached(project, &host).unwrap();
    let reanalyzed = ANALYZED_SOURCES.take();
    assert_eq!(reanalyzed, [app, app]);
    assert_eq!(updated.analysis().first_error(), None);

    // Adding a new trait + foreign-target impl (`impl Marker for color::Styled`) has global impact
    // and must trigger re-analysis of `color` too.
    let app_v4 = format!(
        "{app_v3}\ntrait Marker {{ fn mark(&self) -> i32; }}\nimpl Marker for crate::color::Styled {{ fn mark(&self) -> i32 {{ 1 }} }}\n"
    );
    edit(&mut session, project, app, &app_v4);
    let updated = session.analyze_project_cached(project, &host).unwrap();
    let reanalyzed = ANALYZED_SOURCES.take();
    assert!(
        reanalyzed.contains(&app) && reanalyzed.contains(&color),
        "global trait/foreign-impl addition must re-analyze all modules: {reanalyzed:?}"
    );
    assert_eq!(updated.analysis().first_error(), None);
}
