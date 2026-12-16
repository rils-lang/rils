use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "rils-analyzer-explicit-mod-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn completion_labels(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap_or(&Vec::new())
        .iter()
        .filter_map(|item| {
            item["filterText"]
                .as_str()
                .or_else(|| item["label"].as_str())
                .map(str::to_owned)
        })
        .collect()
}

fn new_server(projects: Vec<Project>) -> (Server, Connection) {
    let (connection, client) = Connection::memory();
    (
        Server {
            connection,
            documents: HashMap::new(),
            workspace_documents: HashSet::new(),
            project_paths: Default::default(),
            hosts: HostContexts::default(),
            projects,
            compilation: CompilationSession::default(),
            next_source_id: 1,
        },
        client,
    )
}

#[test]
fn package_completions_hover_mod_goto_definition_and_live_unlinked_warnings() {
    let ws = ScratchDir::new("pkg");
    let color = ws.0.join("color");
    let app = ws.0.join("app");
    fs::create_dir_all(color.join("src")).unwrap();
    fs::create_dir_all(app.join("src")).unwrap();

    fs::write(
        color.join("rils.toml"),
        "[project]\nname = \"color\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(
        color.join("src/lib.rils"),
        r#"
mod internal;
pub mod gradient;
pub use crate::internal::{Rgba8, parse_color};

pub fn version() -> i32 { 1 }
"#,
    )
    .unwrap();
    fs::write(
        color.join("src/internal.rils"),
        "pub struct Rgba8 { pub r: i32 }\npub fn parse_color(v: i32) -> Rgba8 { Rgba8 { r: v } }\n",
    )
    .unwrap();
    fs::write(
        color.join("src/gradient.rils"),
        "pub fn mix(v: i32) -> i32 { v + 1 }\n",
    )
    .unwrap();
    fs::write(
        color.join("src/main.rils"),
        "pub fn demo_main_only() -> i32 { 99 }\nfn main() -> i32 { color::version() }\n",
    )
    .unwrap();

    fs::write(
        app.join("rils.toml"),
        "[project]\nname = \"app\"\nsrc = \"src\"\n\n[dependencies]\ncolor = { path = \"../color\" }\n",
    )
    .unwrap();
    fs::write(app.join("src/helper.rils"), "pub fn help() -> i32 { 7 }\n").unwrap();
    fs::write(
        app.join("src/extra.rils"),
        "pub fn extra_value() -> i32 { 42 }\n",
    )
    .unwrap();
    let app_main_path = app.join("src/main.rils");
    let main_initial = "mod helper;\nuse color::parse_color;\nfn main() -> i32 {\n    let c = parse_color(1);\n    c.r + color::gradient::mix(2) + crate::helper::help()\n}\n";
    fs::write(&app_main_path, main_initial).unwrap();

    let project = Project::from_file(app.join("rils.toml")).unwrap();
    let (mut server, _client) = new_server(vec![project]);
    server.load_workspace().unwrap();

    let main_uri = path_to_file_uri(&app_main_path);
    let helper_uri = path_to_file_uri(&app.join("src/helper.rils"));
    let extra_uri = path_to_file_uri(&app.join("src/extra.rils"));

    // 1. Clean diagnostics on `main.rils`, and Warning on unlinked `extra.rils`.
    let main_analysis = server.documents[&main_uri].analysis.as_ref().unwrap();
    assert!(
        main_analysis.diagnostics.is_empty(),
        "unexpected main diagnostics: {:?}",
        main_analysis.diagnostics
    );
    let extra_analysis = server.documents[&extra_uri].analysis.as_ref().unwrap();
    assert!(
        extra_analysis.diagnostics.iter().any(|d| {
            d.severity == DiagnosticSeverity::Warning
                && d.message.contains("not included in the module tree")
                && d.message.contains("mod extra;")
        }),
        "expected unlinked warning on extra.rils, got {:?}",
        extra_analysis.diagnostics
    );

    // 2. Goto-definition on `mod helper;` jumps directly to `helper.rils` at 0:0.
    let [line, character] = position(main_initial, main_initial.find("helper;").unwrap() + 1);
    let mod_def = server
        .definition(
            &json!({
                "textDocument": { "uri": main_uri },
                "position": { "line": line, "character": character }
            }),
            true,
        )
        .unwrap();
    assert_eq!(mod_def["uri"].as_str(), Some(helper_uri.as_str()));
    assert_eq!(mod_def["range"]["start"]["line"], 0);
    assert_eq!(mod_def["range"]["start"]["character"], 0);

    // 3. Hover on `color::gradient::mix` shows `color::gradient` (NOT `crate::color::gradient`).
    let [line, character] = position(main_initial, main_initial.find("mix(2)").unwrap() + 1);
    let mix_hover = server
        .hover(&json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    let mix_hover_text = mix_hover["contents"]["value"].as_str().unwrap_or_default();
    assert!(
        mix_hover_text.contains("color::gradient") && !mix_hover_text.contains("crate::color"),
        "expected `color::gradient` hover without `crate::color`, got {mix_hover}"
    );

    // 4. `color::` completion exposes ONLY `lib.rils` public API (never `lib`, `main`, or private `internal`).
    let with_color_dot = "mod helper;\nfn main() {\n    color::\n}\n";
    server
        .update_document(main_uri.clone(), with_color_dot.into())
        .unwrap();
    let [line, character] = position(
        with_color_dot,
        with_color_dot.find("color::").unwrap() + "color::".len(),
    );
    let color_items = completion_labels(
        &server
            .completion(&json!({
                "textDocument": { "uri": main_uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap(),
    );
    for expected in ["Rgba8", "parse_color", "version", "gradient"] {
        assert!(
            color_items.iter().any(|name| name == expected),
            "missing `{expected}` in color:: completions: {color_items:?}"
        );
    }
    for forbidden in ["lib", "main", "internal", "demo_main_only"] {
        assert!(
            !color_items.iter().any(|name| name == forbidden),
            "forbidden `{forbidden}` leaked into color:: completions: {color_items:?}"
        );
    }

    // 5. `crate::` completion in `app/src/main.rils` shows `helper`, MUST NOT show `color`.
    let with_crate_dot = "mod helper;\nfn main() {\n    crate::\n}\n";
    server
        .update_document(main_uri.clone(), with_crate_dot.into())
        .unwrap();
    let [line, character] = position(
        with_crate_dot,
        with_crate_dot.find("crate::").unwrap() + "crate::".len(),
    );
    let crate_items = completion_labels(
        &server
            .completion(&json!({
                "textDocument": { "uri": main_uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap(),
    );
    assert!(
        crate_items.iter().any(|name| name == "helper"),
        "missing `helper` in crate:: completions: {crate_items:?}"
    );
    assert!(
        !crate_items.iter().any(|name| name == "color"),
        "external package `color` must not appear in crate:: completions: {crate_items:?}"
    );

    // 6. Live unsaved edit adding `mod extra;` immediately clears the unlinked warning and resolves `extra::extra_value()`.
    let with_extra = "mod helper;\nmod extra;\nfn main() -> i32 { crate::extra::extra_value() }\n";
    server
        .update_document(main_uri.clone(), with_extra.into())
        .unwrap();
    assert!(
        server.documents[&main_uri]
            .analysis
            .as_ref()
            .unwrap()
            .diagnostics
            .is_empty(),
        "{:?}",
        server.documents[&main_uri].analysis
    );
    assert!(
        server.documents[&extra_uri]
            .analysis
            .as_ref()
            .unwrap()
            .diagnostics
            .is_empty(),
        "adding `mod extra;` must clear unlinked warning: {:?}",
        server.documents[&extra_uri].analysis
    );

    // 7. Using `crate::color::...` produces the explicit migration diagnostic.
    let bad_crate_dep = "use crate::color::version;\nfn main() -> i32 { version() }\n";
    server
        .update_document(main_uri.clone(), bad_crate_dep.into())
        .unwrap();
    let bad_diags = &server.documents[&main_uri]
        .analysis
        .as_ref()
        .unwrap()
        .diagnostics;
    assert!(
        bad_diags.iter().any(|d| d
            .message
            .contains("external package `color` cannot be referenced via `crate::color`")),
        "expected external-package migration diagnostic, got {bad_diags:?}"
    );
}
