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

fn decode_semantic_tokens(value: &Value) -> Vec<(u32, u32, u32, u32, u32)> {
    let raw = value["data"].as_array().expect("semantic tokens data");
    let mut line = 0_u32;
    let mut character = 0_u32;
    let mut out = Vec::new();
    for chunk in raw.chunks_exact(5) {
        let delta_line = chunk[0].as_u64().unwrap() as u32;
        let delta_start = chunk[1].as_u64().unwrap() as u32;
        let length = chunk[2].as_u64().unwrap() as u32;
        let token_type = chunk[3].as_u64().unwrap() as u32;
        let modifiers = chunk[4].as_u64().unwrap() as u32;
        line += delta_line;
        character = if delta_line == 0 {
            character + delta_start
        } else {
            delta_start
        };
        out.push((line, character, length, token_type, modifiers));
    }
    out
}

#[test]
fn use_module_segments_support_goto_definition_and_crate_super_highlight_as_keywords() {
    let ws = ScratchDir::new("mod-nav");
    let color = ws.0.join("color");
    let app = ws.0.join("app");
    fs::create_dir_all(color.join("src")).unwrap();
    fs::create_dir_all(app.join("src")).unwrap();

    fs::write(
        color.join("rils.toml"),
        "[project]\nname = \"color\"\nsrc = \"src\"\n",
    )
    .unwrap();
    let color_lib_text = "mod internal;\npub mod gradient;\npub use crate::internal::{Rgba8, parse_color};\npub use crate::gradient::mix;\n";
    fs::write(color.join("src/lib.rils"), color_lib_text).unwrap();
    fs::write(
        color.join("src/internal.rils"),
        "pub struct Rgba8 { pub r: i32 }\npub fn parse_color(v: i32) -> Rgba8 { Rgba8 { r: v } }\n",
    )
    .unwrap();
    let gradient_text = "use super::internal::Rgba8;\npub fn mix(c: Rgba8) -> i32 { c.r + 1 }\n";
    fs::write(color.join("src/gradient.rils"), gradient_text).unwrap();

    fs::write(
        app.join("rils.toml"),
        "[project]\nname = \"app\"\nsrc = \"src\"\n\n[dependencies]\ncolor = { path = \"../color\" }\n",
    )
    .unwrap();
    let app_main_text = "mod inline_mod {\n    pub fn one() -> i32 { 1 }\n}\nuse crate::inline_mod::one;\nuse color::gradient;\nuse color::parse_color;\nfn main() -> i32 {\n    let c = parse_color(1);\n    color::gradient::mix(c) + gradient::mix(c) + one()\n}\n";
    fs::write(app.join("src/main.rils"), app_main_text).unwrap();

    let project = Project::from_file(app.join("rils.toml")).unwrap();
    let (mut server, _client) = new_server(vec![project]);
    server.load_workspace().unwrap();

    let color_lib_uri = path_to_file_uri(&color.join("src/lib.rils"));
    let internal_uri = path_to_file_uri(&color.join("src/internal.rils"));
    let gradient_uri = path_to_file_uri(&color.join("src/gradient.rils"));
    let app_main_uri = path_to_file_uri(&app.join("src/main.rils"));

    let def_at = |server: &Server, uri: &str, text: &str, needle: &str, advance: usize| {
        let [line, character] = position(text, text.find(needle).unwrap() + advance);
        server
            .definition(
                &json!({
                    "textDocument": { "uri": uri },
                    "position": { "line": line, "character": character }
                }),
                true,
            )
            .unwrap()
    };

    // 1. `pub use crate::internal::{Rgba8, parse_color};` and `pub use crate::gradient::mix;`:
    //    `internal` / `gradient` jump to their module files, while `crate` and `super` do not jump.
    let loc = def_at(
        &server,
        &color_lib_uri,
        color_lib_text,
        "crate::internal::",
        "crate::".len() + 2,
    );
    assert_eq!(loc["uri"].as_str(), Some(internal_uri.as_str()));
    assert_eq!(loc["range"]["start"]["line"], 0);
    assert_eq!(loc["range"]["start"]["character"], 0);
    let loc = def_at(
        &server,
        &color_lib_uri,
        color_lib_text,
        "crate::gradient::mix;",
        "crate::".len() + 2,
    );
    assert_eq!(loc["uri"].as_str(), Some(gradient_uri.as_str()));
    assert_eq!(loc["range"]["start"]["line"], 0);
    assert_eq!(loc["range"]["start"]["character"], 0);
    assert!(
        def_at(
            &server,
            &color_lib_uri,
            color_lib_text,
            "crate::gradient::mix;",
            2
        )
        .is_null(),
        "`crate` in single-path `use` must not jump to target item/module"
    );
    assert!(
        def_at(
            &server,
            &color_lib_uri,
            color_lib_text,
            "crate::internal::",
            2
        )
        .is_null(),
        "`crate` in grouped `use` must not jump"
    );
    assert!(
        def_at(
            &server,
            &gradient_uri,
            gradient_text,
            "super::internal::",
            2
        )
        .is_null(),
        "`super` in `use` must not jump"
    );

    // 2. Hover on `mod internal;` returns valid markdown hover (not a location object).
    let [line, character] = position(
        color_lib_text,
        color_lib_text.find("internal;").unwrap() + 1,
    );
    let mod_hover = server
        .hover(&json!({
            "textDocument": { "uri": color_lib_uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    assert!(
        mod_hover["contents"]["value"]
            .as_str()
            .is_some_and(|value| value.contains("internal")),
        "expected markdown hover on `mod internal;`, got {mod_hover}"
    );
    assert!(mod_hover.get("uri").is_none());

    // 3. `use super::internal::Rgba8;` -> `internal` jumps to `internal.rils:0:0`.
    let loc = def_at(
        &server,
        &gradient_uri,
        gradient_text,
        "super::internal::",
        "super::".len() + 2,
    );
    assert_eq!(loc["uri"].as_str(), Some(internal_uri.as_str()));
    assert_eq!(loc["range"]["start"]["line"], 0);

    // 4. `use color::gradient;`, `color::gradient::mix(c)`, and `gradient::mix(c)` jump to file roots.
    for (needle, advance, expected_uri) in [
        (
            "use color::gradient;",
            "use ".len() + 1,
            color_lib_uri.as_str(),
        ),
        (
            "use color::gradient;",
            "use color::".len() + 2,
            gradient_uri.as_str(),
        ),
        ("color::gradient::mix", 1, color_lib_uri.as_str()),
        (
            "color::gradient::mix",
            "color::".len() + 2,
            gradient_uri.as_str(),
        ),
        ("gradient::mix(c)", 2, gradient_uri.as_str()),
    ] {
        let loc = def_at(&server, &app_main_uri, app_main_text, needle, advance);
        assert_eq!(
            loc["uri"].as_str(),
            Some(expected_uri),
            "unexpected goto-definition target for `{needle}` (+{advance}): {loc}"
        );
        assert_eq!(loc["range"]["start"]["line"], 0);
        assert_eq!(loc["range"]["start"]["character"], 0);
    }

    // 5. Inline `mod inline_mod { ... }` referenced in `use crate::inline_mod::one;` jumps to `mod inline_mod`.
    let loc = def_at(
        &server,
        &app_main_uri,
        app_main_text,
        "crate::inline_mod::",
        "crate::".len() + 2,
    );
    assert_eq!(loc["uri"].as_str(), Some(app_main_uri.as_str()));
    assert_eq!(loc["range"]["start"]["line"], 0);
    assert_eq!(loc["range"]["start"]["character"], "mod ".len() as u64);

    // 6. Semantic tokens highlight `crate` and `super` as keyword (11), without duplicate/overlapping spans.
    let lib_tokens = decode_semantic_tokens(
        &server
            .semantic_tokens(&json!({ "textDocument": { "uri": color_lib_uri } }))
            .unwrap(),
    );
    let [crate_line, crate_col] = position(color_lib_text, color_lib_text.find("crate::").unwrap());
    let crate_tokens: Vec<_> = lib_tokens
        .iter()
        .filter(|&&(l, c, _, _, _)| l == crate_line && c == crate_col)
        .collect();
    assert_eq!(
        crate_tokens.len(),
        1,
        "expected exactly one deduplicated semantic token for `crate`: {lib_tokens:?}"
    );
    assert_eq!(
        crate_tokens[0].3, 11,
        "`crate` must be highlighted as keyword (11), got {:?}",
        crate_tokens[0]
    );
    let [internal_line, internal_col] = position(
        color_lib_text,
        color_lib_text.find("crate::internal::").unwrap() + "crate::".len(),
    );
    let internal_tokens: Vec<_> = lib_tokens
        .iter()
        .filter(|&&(l, c, _, _, _)| l == internal_line && c == internal_col)
        .collect();
    assert_eq!(
        internal_tokens.len(),
        1,
        "expected exactly one deduplicated semantic token for `internal`: {lib_tokens:?}"
    );
    assert_eq!(internal_tokens[0].3, 10);

    let gradient_tokens = decode_semantic_tokens(
        &server
            .semantic_tokens(&json!({ "textDocument": { "uri": gradient_uri } }))
            .unwrap(),
    );
    let [super_line, super_col] = position(gradient_text, gradient_text.find("super::").unwrap());
    let super_token = gradient_tokens
        .iter()
        .find(|&&(l, c, _, _, _)| l == super_line && c == super_col)
        .expect("semantic token for `super`");
    assert_eq!(
        super_token.3, 11,
        "`super` must be highlighted as keyword (11), got {super_token:?}"
    );
}

#[test]
fn dual_target_lib_resolves_and_completes_direct_dependencies() {
    let ws = ScratchDir::new("dual-lib-dep");
    let color = ws.0.join("color");
    let app = ws.0.join("app");
    fs::create_dir_all(color.join("src")).unwrap();
    fs::create_dir_all(app.join("src")).unwrap();

    fs::write(
        color.join("rils.toml"),
        "[project]\nname = \"color\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(color.join("src/lib.rils"), "pub mod palette;\n").unwrap();
    fs::write(
        color.join("src/palette.rils"),
        "pub fn crimson() -> i32 { 220 }\n",
    )
    .unwrap();

    fs::write(
        app.join("rils.toml"),
        "[project]\nname = \"app\"\nsrc = \"src\"\n\n[dependencies]\ncolor = { path = \"../color\" }\n",
    )
    .unwrap();
    let app_lib_path = app.join("src/lib.rils");
    let app_main_path = app.join("src/main.rils");
    fs::write(
        &app_lib_path,
        "use color::palette;\npub fn run() -> i32 { palette::crimson() }\n",
    )
    .unwrap();
    fs::write(
        &app_main_path,
        "use app::run;\nfn main() -> i32 { run() }\n",
    )
    .unwrap();

    let project = Project::from_file(app.join("rils.toml")).unwrap();
    let (mut server, _client) = new_server(vec![project]);
    server.load_workspace().unwrap();

    let app_lib_uri = path_to_file_uri(&app_lib_path);
    let app_main_uri = path_to_file_uri(&app_main_path);
    assert!(
        server.documents[&app_lib_uri]
            .analysis
            .as_ref()
            .unwrap()
            .diagnostics
            .is_empty(),
        "unexpected diagnostics in dual-target lib.rils: {:?}",
        server.documents[&app_lib_uri].analysis
    );
    assert!(
        server.documents[&app_main_uri]
            .analysis
            .as_ref()
            .unwrap()
            .diagnostics
            .is_empty(),
        "unexpected diagnostics in dual-target main.rils: {:?}",
        server.documents[&app_main_uri].analysis
    );

    // `color::` completion inside dual-target `lib.rils` shows `palette`.
    let with_color_dot = "pub fn run() {\n    color::\n}\n";
    server
        .update_document(app_lib_uri.clone(), with_color_dot.into())
        .unwrap();
    let [line, character] = position(
        with_color_dot,
        with_color_dot.find("color::").unwrap() + "color::".len(),
    );
    let color_items = completion_labels(
        &server
            .completion(&json!({
                "textDocument": { "uri": app_lib_uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap(),
    );
    assert!(
        color_items.iter().any(|name| name == "palette"),
        "expected `palette` in color:: completions inside dual-target lib.rils, got {color_items:?}"
    );
}
