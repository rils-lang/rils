use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "rils-analyzer-doc-comments-{tag}-{}-{}",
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

fn hover_text(server: &Server, uri: &str, text: &str, offset: usize) -> String {
    let [line, character] = position(text, offset);
    let response = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    response["contents"]["value"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn find_completion<'a>(items: &'a Value, name: &str) -> &'a Value {
    items
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            item["filterText"].as_str() == Some(name) || item["label"].as_str() == Some(name)
        })
        .unwrap_or_else(|| panic!("missing completion `{name}` in {items}"))
}

#[test]
fn same_file_hover_completion_and_signature_help_render_markdown_docs() {
    let text = concat!(
        "/// # Config\n",
        "///\n",
        "/// - `timeout`: request deadline\n",
        "///\n",
        "/// ```rils\n",
        "/// let c = Config::new(10);\n",
        "/// ```\n",
        "#[derive(\n",
        "    Debug,\n",
        "    Clone,\n",
        ")]\n",
        "pub struct Config {\n",
        "    /// Timeout in **seconds**.\n",
        "    pub timeout: i32,\n",
        "}\n",
        "impl Config {\n",
        "    /// Construct a new `Config`.\n",
        "    pub fn new(timeout: i32) -> Config {\n",
        "        Config { timeout }\n",
        "    }\n",
        "    /// Multiply the timeout by `factor`.\n",
        "    pub fn doubled(&self, factor: i32) -> i32 {\n",
        "        self.timeout * factor\n",
        "    }\n",
        "}\n",
        "/// Execution mode.\n",
        "pub enum Mode {\n",
        "    /// Run as fast as possible.\n",
        "    Fast,\n",
        "    /// Run with custom rate.\n",
        "    Custom {\n",
        "        /// Iterations per second.\n",
        "        rate: i32,\n",
        "    },\n",
        "}\n",
        "/// Greeting contract.\n",
        "pub trait Greeter {\n",
        "    /// Format a greeting message.\n",
        "    fn greet(&self, target: &str) -> string;\n",
        "}\n",
        "impl Greeter for Config {\n",
        "    fn greet(&self, target: &str) -> string {\n",
        "        format!(\"hi {}\", target)\n",
        "    }\n",
        "}\n",
        "/// Alias for `Config`.\n",
        "pub type ConfigAlias = Config;\n",
        "/// Default timeout constant.\n",
        "pub const DEFAULT_TIMEOUT: i32 = 30;\n",
        "/// Global tag string.\n",
        "static GLOBAL_TAG: &str = \"v1\";\n",
        "/// Add two numbers together.\n",
        "fn add(a: i32, b: i32) -> i32 {\n",
        "    a + b\n",
        "}\n",
        "/// Wrap an expression as-is.\n",
        "macro wrap {\n",
        "    ($x:expr) => { $x };\n",
        "}\n",
        "/// Outer inline module doc.\n",
        "mod inline_mod {\n",
        "    //! Inner inline module doc.\n",
        "    /// Ping helper.\n",
        "    pub fn ping() -> i32 { 1 }\n",
        "}\n",
        "//// Four-slash comment must be ignored.\n",
        "fn undocumented() -> i32 { 0 }\n",
        "fn main() {\n",
        "    /// Local binding doc must be ignored.\n",
        "    let cfg: ConfigAlias = Config::new(DEFAULT_TIMEOUT);\n",
        "    let _d = cfg.doubled(2);\n",
        "    let _t = cfg.timeout;\n",
        "    let _g = cfg.greet(GLOBAL_TAG);\n",
        "    let _m = Mode::Fast;\n",
        "    let _c = Mode::Custom { rate: 5 };\n",
        "    let _s = add(1, 2);\n",
        "    let _w = wrap!(1);\n",
        "    let _p = inline_mod::ping();\n",
        "    let _u = undocumented();\n",
        "}\n",
    );
    let uri = "file:///doc-comments-same-file.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server
        .open_document(uri.clone(), text.to_owned(), Some(1))
        .unwrap();

    // Hover checks across definitions and call/reference sites.
    let cfg_def_hover = hover_text(&server, &uri, text, text.find("struct Config").unwrap() + 8);
    assert!(cfg_def_hover.contains("# Config"), "{cfg_def_hover}");
    assert!(
        cfg_def_hover.contains("- `timeout`: request deadline"),
        "{cfg_def_hover}"
    );
    assert!(
        cfg_def_hover.contains("```rils\nlet c = Config::new(10);\n```"),
        "{cfg_def_hover}"
    );

    let alias_use_hover = hover_text(&server, &uri, text, text.find("ConfigAlias =").unwrap() + 2);
    assert!(
        alias_use_hover.contains("Alias for `Config`."),
        "{alias_use_hover}"
    );

    let const_use_hover = hover_text(
        &server,
        &uri,
        text,
        text.find("new(DEFAULT_TIMEOUT)").unwrap() + 6,
    );
    assert!(
        const_use_hover.contains("Default timeout constant."),
        "{const_use_hover}"
    );

    let static_use_hover = hover_text(
        &server,
        &uri,
        text,
        text.find("greet(GLOBAL_TAG)").unwrap() + 8,
    );
    assert!(
        static_use_hover.contains("Global tag string."),
        "{static_use_hover}"
    );

    let method_call_hover = hover_text(
        &server,
        &uri,
        text,
        text.find("cfg.doubled(2)").unwrap() + 5,
    );
    assert!(
        method_call_hover.contains("Multiply the timeout by `factor`."),
        "{method_call_hover}"
    );

    let field_use_hover = hover_text(&server, &uri, text, text.find("cfg.timeout").unwrap() + 5);
    assert!(
        field_use_hover.contains("Timeout in **seconds**."),
        "{field_use_hover}"
    );

    let trait_call_hover = hover_text(&server, &uri, text, text.find("cfg.greet(").unwrap() + 5);
    assert!(
        trait_call_hover.contains("Format a greeting message."),
        "{trait_call_hover}"
    );

    let variant_use_hover = hover_text(&server, &uri, text, text.find("Mode::Fast").unwrap() + 7);
    assert!(
        variant_use_hover.contains("Run as fast as possible."),
        "{variant_use_hover}"
    );

    let fn_call_hover = hover_text(&server, &uri, text, text.find("add(1, 2)").unwrap() + 1);
    assert!(
        fn_call_hover.contains("Add two numbers together."),
        "{fn_call_hover}"
    );

    let macro_call_hover = hover_text(&server, &uri, text, text.find("wrap!(1)").unwrap() + 1);
    assert!(
        macro_call_hover.contains("Wrap an expression as-is."),
        "{macro_call_hover}"
    );

    let mod_use_hover = hover_text(
        &server,
        &uri,
        text,
        text.find("inline_mod::ping").unwrap() + 2,
    );
    assert!(
        mod_use_hover.contains("Outer inline module doc.")
            && mod_use_hover.contains("Inner inline module doc."),
        "{mod_use_hover}"
    );

    let undoc_hover = hover_text(
        &server,
        &uri,
        text,
        text.find("undocumented()").unwrap() + 2,
    );
    assert!(
        !undoc_hover.contains("Four-slash"),
        "//// must not be treated as doc comment: {undoc_hover}"
    );

    let local_hover = hover_text(&server, &uri, text, text.find("let cfg:").unwrap() + 5);
    assert!(
        !local_hover.contains("Local binding doc"),
        "local let binding must not pick up doc comments: {local_hover}"
    );

    // Completion documentation checks: unqualified, dot, record literal, associated paths.
    let [unq_line, unq_char] = position(text, text.find("let _u =").unwrap() + "let _u = ".len());
    let unq_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": unq_line, "character": unq_char }
        }))
        .unwrap();
    let add_item = find_completion(&unq_items, "add");
    assert_eq!(add_item["documentation"]["kind"], "markdown");
    assert!(
        add_item["documentation"]["value"]
            .as_str()
            .is_some_and(|v| v.contains("Add two numbers together.")),
        "{add_item}"
    );

    let [dot_line, dot_char] = position(text, text.find("cfg.doubled").unwrap() + "cfg.".len());
    let dot_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": dot_line, "character": dot_char }
        }))
        .unwrap();
    for (name, expected_doc) in [
        ("timeout", "Timeout in **seconds**."),
        ("doubled", "Multiply the timeout by `factor`."),
        ("greet", "Format a greeting message."),
    ] {
        let item = find_completion(&dot_items, name);
        assert_eq!(item["documentation"]["kind"], "markdown", "{item}");
        assert!(
            item["documentation"]["value"]
                .as_str()
                .is_some_and(|v| v.contains(expected_doc)),
            "expected `{expected_doc}` on dot completion `{name}`, got {item}"
        );
    }

    let [rec_line, rec_char] = position(
        text,
        text.find("Mode::Custom { rate").unwrap() + "Mode::Custom { ".len(),
    );
    let rec_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": rec_line, "character": rec_char }
        }))
        .unwrap();
    let rate_item = find_completion(&rec_items, "rate");
    assert_eq!(rate_item["documentation"]["kind"], "markdown");
    assert!(
        rate_item["documentation"]["value"]
            .as_str()
            .is_some_and(|v| v.contains("Iterations per second.")),
        "{rate_item}"
    );

    let [path_line, path_char] = position(
        text,
        text.find("Config::new(DEFAULT").unwrap() + "Config::".len(),
    );
    let path_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": path_line, "character": path_char }
        }))
        .unwrap();
    let new_item = find_completion(&path_items, "new");
    assert_eq!(new_item["documentation"]["kind"], "markdown");
    assert!(
        new_item["documentation"]["value"]
            .as_str()
            .is_some_and(|v| v.contains("Construct a new `Config`.")),
        "{new_item}"
    );

    // Signature help documentation checks: free fn, inherent method, trait method, user macro.
    for (needle, expected_doc) in [
        ("add(1", "Add two numbers together."),
        ("cfg.doubled(2", "Multiply the timeout by `factor`."),
        ("cfg.greet(GLOBAL", "Format a greeting message."),
        ("wrap!(1", "Wrap an expression as-is."),
    ] {
        let open_pos = text.find(needle).unwrap() + needle.find('(').unwrap() + 1;
        let [line, character] = position(text, open_pos);
        let sig = server
            .signature_help(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap();
        assert_eq!(
            sig["signatures"][0]["documentation"]["kind"], "markdown",
            "expected markdown doc in signature help for `{needle}`: {sig}"
        );
        assert!(
            sig["signatures"][0]["documentation"]["value"]
                .as_str()
                .is_some_and(|v| v.contains(expected_doc)),
            "expected `{expected_doc}` in signature help for `{needle}`: {sig}"
        );
    }
}

#[test]
fn cross_file_reexport_and_dependency_crate_docs_work_end_to_end() {
    let ws = ScratchDir::new("dep-docs");
    let dep = ws.0.join("dep");
    let app = ws.0.join("app");
    fs::create_dir_all(dep.join("src")).unwrap();
    fs::create_dir_all(app.join("src")).unwrap();

    fs::write(
        dep.join("rils.toml"),
        "[project]\nname = \"dep\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(
        dep.join("src/lib.rils"),
        concat!(
            "//! Dep crate root documentation.\n",
            "//!\n",
            "//! Provides [`Item`], [`Item::scale`], [`sub::compute`], and [`UnresolvedType`].\n",
            "\n",
            "mod hidden;\n",
            "/// Outer submodule doc.\n",
            "pub mod sub;\n",
            "pub use crate::hidden::{Item, make_item};\n",
        ),
    )
    .unwrap();
    fs::write(
        dep.join("src/sub.rils"),
        concat!(
            "//! Inner submodule documentation.\n",
            "\n",
            "/// Compute `x + 1`.\n",
            "pub fn compute(x: i32) -> i32 {\n",
            "    x + 1\n",
            "}\n",
        ),
    )
    .unwrap();
    fs::write(
        dep.join("src/hidden.rils"),
        concat!(
            "/// Re-exported struct doc.\n",
            "pub struct Item {\n",
            "    /// Re-exported field doc.\n",
            "    pub value: i32,\n",
            "}\n",
            "impl Item {\n",
            "    /// Scale `value` by `k`.\n",
            "    pub fn scale(&self, k: i32) -> i32 {\n",
            "        self.value * k\n",
            "    }\n",
            "}\n",
            "/// Re-exported factory doc.\n",
            "pub fn make_item(value: i32) -> Item {\n",
            "    Item { value }\n",
            "}\n",
        ),
    )
    .unwrap();

    fs::write(
        app.join("rils.toml"),
        "[project]\nname = \"app\"\nsrc = \"src\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n",
    )
    .unwrap();
    let app_main_path = app.join("src/main.rils");
    let main_text = concat!(
        "use dep::make_item;\n",
        "use dep::sub;\n",
        "fn main() -> i32 {\n",
        "    let item = make_item(3);\n",
        "    item.scale(2) + item.value + sub::compute(1) + dep::sub::compute(2)\n",
        "}\n",
    );
    fs::write(&app_main_path, main_text).unwrap();

    let project = Project::from_file(app.join("rils.toml")).unwrap();
    let (mut server, _client) = new_server(vec![project]);
    server.load_workspace().unwrap();
    let main_uri = path_to_file_uri(&app_main_path);

    // 1. Dependency crate root `dep` hover includes `//!` crate doc and resolves intra-doc links.
    let dep_hover = hover_text(
        &server,
        &main_uri,
        main_text,
        main_text.find("dep::sub::").unwrap() + 1,
    );
    assert!(
        dep_hover.contains("```rils\ndep\n```")
            && dep_hover.contains("Dep crate root documentation.")
            && dep_hover.contains("[`Item`](file://")
            && dep_hover.contains("hidden.rils#L")
            && dep_hover.contains("[`Item::scale`](file://")
            && dep_hover.contains("[`sub::compute`](file://")
            && dep_hover.contains("sub.rils#L")
            && dep_hover.contains("`UnresolvedType`")
            && !dep_hover.contains("[`UnresolvedType`]"),
        "{dep_hover}"
    );

    // 2. Dependency submodule `sub` combines outer `///` on `pub mod sub;` + inner `//!` in `sub.rils`.
    let sub_hover = hover_text(
        &server,
        &main_uri,
        main_text,
        main_text.find("dep::sub::compute").unwrap() + 6,
    );
    assert!(
        sub_hover.contains("Outer submodule doc.")
            && sub_hover.contains("Inner submodule documentation."),
        "{sub_hover}"
    );

    // 3. Re-exported function, method, field, and submodule function hover across dependency crate.
    let make_hover = hover_text(
        &server,
        &main_uri,
        main_text,
        main_text.find("make_item(3)").unwrap() + 2,
    );
    assert!(
        make_hover.contains("Re-exported factory doc."),
        "{make_hover}"
    );

    let scale_hover = hover_text(
        &server,
        &main_uri,
        main_text,
        main_text.find("item.scale(2)").unwrap() + 6,
    );
    assert!(
        scale_hover.contains("Scale `value` by `k`.") && !scale_hover.contains("crate::dep"),
        "{scale_hover}"
    );

    let value_hover = hover_text(
        &server,
        &main_uri,
        main_text,
        main_text.find("item.value").unwrap() + 6,
    );
    assert!(
        value_hover.contains("Re-exported field doc."),
        "{value_hover}"
    );

    let compute_hover = hover_text(
        &server,
        &main_uri,
        main_text,
        main_text.find("sub::compute(1)").unwrap() + 6,
    );
    assert!(
        compute_hover.contains("Compute `x + 1`."),
        "{compute_hover}"
    );

    // 4. Qualified completion `dep::` carries docs for re-exported items and submodules.
    let [dep_line, dep_char] = position(
        main_text,
        main_text.find("dep::sub::compute").unwrap() + "dep::".len(),
    );
    let dep_items = server
        .completion(&json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": dep_line, "character": dep_char }
        }))
        .unwrap();
    let make_comp = find_completion(&dep_items, "make_item");
    assert_eq!(make_comp["documentation"]["kind"], "markdown");
    assert!(
        make_comp["documentation"]["value"]
            .as_str()
            .is_some_and(|v| v.contains("Re-exported factory doc.")),
        "{make_comp}"
    );
    let sub_comp = find_completion(&dep_items, "sub");
    assert_eq!(sub_comp["documentation"]["kind"], "markdown");
    assert!(
        sub_comp["documentation"]["value"]
            .as_str()
            .is_some_and(|v| {
                v.contains("Outer submodule doc.") && v.contains("Inner submodule documentation.")
            }),
        "{sub_comp}"
    );

    // 5. Dot completion on dependency type `item.` carries method & field docs.
    let [dot_line, dot_char] = position(
        main_text,
        main_text.find("item.scale").unwrap() + "item.".len(),
    );
    let dot_items = server
        .completion(&json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": dot_line, "character": dot_char }
        }))
        .unwrap();
    let scale_comp = find_completion(&dot_items, "scale");
    assert!(
        scale_comp["documentation"]["value"]
            .as_str()
            .is_some_and(|v| v.contains("Scale `value` by `k`.")),
        "{scale_comp}"
    );
    let value_comp = find_completion(&dot_items, "value");
    assert!(
        value_comp["documentation"]["value"]
            .as_str()
            .is_some_and(|v| v.contains("Re-exported field doc.")),
        "{value_comp}"
    );

    // 6. Signature help on cross-package calls includes Markdown docs.
    for (needle, expected_doc) in [
        ("make_item(3", "Re-exported factory doc."),
        ("item.scale(2", "Scale `value` by `k`."),
        ("sub::compute(1", "Compute `x + 1`."),
    ] {
        let open_pos = main_text.find(needle).unwrap() + needle.find('(').unwrap() + 1;
        let [line, character] = position(main_text, open_pos);
        let sig = server
            .signature_help(&json!({
                "textDocument": { "uri": main_uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap();
        assert_eq!(
            sig["signatures"][0]["documentation"]["kind"], "markdown",
            "{sig}"
        );
        assert!(
            sig["signatures"][0]["documentation"]["value"]
                .as_str()
                .is_some_and(|v| v.contains(expected_doc)),
            "expected `{expected_doc}` for `{needle}`: {sig}"
        );
    }

    // 7. Hovering `crate` in `dep/src/lib.rils` omits the `module ` prefix and shows crate `//!` docs.
    let dep_lib_uri = path_to_file_uri(&dep.join("src/lib.rils"));
    let dep_lib_text = fs::read_to_string(dep.join("src/lib.rils")).unwrap();
    let crate_hover = hover_text(
        &server,
        &dep_lib_uri,
        &dep_lib_text,
        dep_lib_text.find("crate::hidden").unwrap() + 1,
    );
    assert!(
        crate_hover.starts_with("```rils\ncrate\n```")
            && !crate_hover.contains("module crate")
            && crate_hover.contains("Dep crate root documentation."),
        "{crate_hover}"
    );

    // 8. Private `mod hidden;` hover uses `mod hidden` (not `module hidden`), matching `pub mod sub;`.
    let private_mod_hover = hover_text(
        &server,
        &dep_lib_uri,
        &dep_lib_text,
        dep_lib_text.find("mod hidden;").unwrap() + "mod ".len() + 1,
    );
    assert_eq!(
        private_mod_hover, "```rils\nmod hidden\n```",
        "{private_mod_hover}"
    );
    let public_mod_hover = hover_text(
        &server,
        &dep_lib_uri,
        &dep_lib_text,
        dep_lib_text.find("pub mod sub;").unwrap() + "pub mod ".len() + 1,
    );
    assert!(
        public_mod_hover.starts_with("```rils\npub mod sub\n```")
            && public_mod_hover.contains("Outer submodule doc.")
            && public_mod_hover.contains("Inner submodule documentation."),
        "{public_mod_hover}"
    );
}
