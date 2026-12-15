use rils_frontend::{
    CompilationSession, ModuleGraph, ProjectSyntax, SourceDatabase, analysis::analyze_program,
    analyze_project_with_host, lex, parse,
};

fn diagnostic_messages(source: &str) -> Vec<(String, &str)> {
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    analysis
        .diagnostics
        .into_iter()
        .map(|d| (d.message, &source[d.span.start..d.span.end]))
        .collect()
}

#[test]
fn forward_called_omitted_return_functions_and_methods_reject_mismatches() {
    let cases = [
        (
            "minigrep match Ok arm calling later unit fn",
            r#"
struct Config { term: string }
impl Config {
    pub fn grep(&self, res: Result<string, string>) -> Result<(), string> {
        match res {
            Ok(content) => run_grep_content(&self.term, content),
            Err(err) => Err(err),
        }
    }
}
fn run_grep_content(term: &str, content: string) {
    let _ = (term, content);
}
"#,
            "match arm expects `Result<(), string>`, found `()`",
            "run_grep_content(&self.term, content)",
        ),
        (
            "direct function tail calling later unit fn",
            r#"
fn caller() -> Result<(), string> {
    later_unit()
}
fn later_unit() {
    let _ = 1;
}
"#,
            "function result expects `Result<(), string>`, found `()`",
            "later_unit()",
        ),
        (
            "if branch calling later unit fn",
            r#"
fn caller(flag: bool) -> Result<(), string> {
    if flag {
        later_unit()
    } else {
        Err("boom".to_string())
    }
}
fn later_unit() {
    let _ = 1;
}
"#,
            "if branch expects `Result<(), string>`, found `()`",
            "later_unit()",
        ),
        (
            "if branch terminated with semicolon vs Result else branch",
            r#"
fn caller(flag: bool) -> Result<(), string> {
    if flag {
        let _ = 1;
    } else {
        Err("boom".to_string())
    }
}
"#,
            "if branch expects `Result<(), string>`, found `()`",
            "{\n        let _ = 1;\n    }",
        ),
        (
            "if let branch terminated with semicolon vs Result else branch",
            r#"
fn caller(opt: Option<i32>) -> Result<(), string> {
    if let Some(v) = opt {
        let _ = v;
    } else {
        Err("missing".to_string())
    }
}
"#,
            "if branch expects `Result<(), string>`, found `()`",
            "{\n        let _ = v;\n    }",
        ),
        (
            "impl method omitting return type called earlier in same impl",
            r#"
struct Worker;
impl Worker {
    pub fn run(&self, res: Result<i32, string>) -> Result<(), string> {
        match res {
            Ok(_) => self.side_effect(),
            Err(err) => Err(err),
        }
    }
    fn side_effect(&self) {
        let _ = 1;
    }
}
"#,
            "match arm expects `Result<(), string>`, found `()`",
            "self.side_effect()",
        ),
        (
            "impl method omitting return type called later in same impl",
            r#"
struct Worker;
impl Worker {
    fn side_effect(&self) {
        let _ = 1;
    }
    pub fn run(&self, res: Result<i32, string>) -> Result<(), string> {
        match res {
            Ok(_) => self.side_effect(),
            Err(err) => Err(err),
        }
    }
}
"#,
            "match arm expects `Result<(), string>`, found `()`",
            "self.side_effect()",
        ),
        (
            "associated impl fn omitting return type",
            r#"
struct Worker;
impl Worker {
    pub fn run(res: Result<i32, string>) -> Result<(), string> {
        match res {
            Ok(_) => Worker::side_effect(),
            Err(err) => Err(err),
        }
    }
    fn side_effect() {
        let _ = 1;
    }
}
"#,
            "match arm expects `Result<(), string>`, found `()`",
            "Worker::side_effect()",
        ),
        (
            "multi-hop forward chain ending in unit",
            r#"
fn a() -> i32 { b() }
fn b() { c() }
fn c() { let _ = 1; }
"#,
            "function result expects `i32`, found `()`",
            "b()",
        ),
    ];

    for (label, source, expected_message, expected_slice) in cases {
        let diags = diagnostic_messages(source);
        assert!(
            diags
                .iter()
                .any(|(msg, slice)| msg == expected_message && *slice == expected_slice),
            "case `{label}` expected (`{expected_message}`, `{expected_slice}`), got: {diags:?}"
        );
    }
}

#[test]
fn valid_forward_inferred_chains_and_uninferable_cycles_behave_soundly() {
    let valid = r#"
struct Calc;
impl Calc {
    pub fn total(&self) -> i32 {
        self.step() + Calc::bonus() + top_a()
    }
    fn step(&self) {
        10
    }
    fn bonus() {
        2
    }
}
fn top_a() { top_b() }
fn top_b() { top_c() }
fn top_c() { 30 }

mod custom {
    use core::collections::HashMap as NativeMap;
    pub struct HashMap { value: i32 }
    impl HashMap {
        pub fn check(&self) -> bool {
            self.native_map().is_empty() && forward_native().is_empty()
        }
        fn native_map(&self) {
            NativeMap::<i32, i32>::new()
        }
    }
    fn forward_native() {
        NativeMap::<i32, i32>::new()
    }
}
"#;
    let diags = diagnostic_messages(valid);
    assert!(diags.is_empty(), "expected no diagnostics, got: {diags:?}");

    // Uninferable recursive cycle must NOT have its call result silently fabricated as Result.
    let cycle = r#"
fn recurse() {
    recurse()
}
fn caller() -> Result<(), string> {
    match Ok(1) {
        Ok(_) => recurse(),
        Err(e) => Err(e),
    }
}
"#;
    let cycle_diags = diagnostic_messages(cycle);
    assert!(
        cycle_diags
            .iter()
            .any(|(msg, _)| msg.contains("cannot infer the function return type")),
        "expected cycle inference error, got: {cycle_diags:?}"
    );
    assert!(
        cycle_diags
            .iter()
            .any(|(msg, _)| msg.contains("cannot infer the type of match arm")),
        "call to uninferable fn must not fabricate Result<(), string>: {cycle_diags:?}"
    );
}

#[test]
fn cross_file_omitted_return_functions_and_methods_reject_mismatches_and_invalidate_cache() {
    let helper_unit = r#"
pub fn work() {
    let _ = 1;
}
pub struct Runner;
impl Runner {
    pub fn step(&self) {
        let _ = 2;
    }
}
"#;
    let main_src = r#"
use crate::helper::{Runner, work};
fn check_fn(res: Result<i32, string>) -> Result<(), string> {
    match res {
        Ok(_) => work(),
        Err(err) => Err(err),
    }
}
fn check_method(r: Runner, res: Result<i32, string>) -> Result<(), string> {
    match res {
        Ok(_) => r.step(),
        Err(err) => Err(err),
    }
}
"#;

    let mut sources = SourceDatabase::default();
    let mut modules = ModuleGraph::default();
    let mut syntax = ProjectSyntax::default();
    for (name, text) in [("helper", helper_unit), ("main", main_src)] {
        let id = sources.set_source(format!("{name}.rils"), text);
        let module = modules.register(name, id);
        syntax.insert_module(module, sources.parse(id).unwrap());
    }
    let analysis = analyze_project_with_host(&syntax, &modules, &rils_host::HostContract::new());
    let messages: Vec<&str> = analysis
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages
            .iter()
            .filter(|m| **m == "match arm expects `Result<(), string>`, found `()`")
            .count(),
        2,
        "expected both cross-file fn and impl method mismatches, got: {messages:?}"
    );

    // Editing the body of an unannotated helper function must invalidate cached dependents.
    let mut session = CompilationSession::default();
    let project_id = session.register_project("app");
    let helper_id = session.sources_mut().set_source("helper.rils", helper_unit);
    let main_id = session.sources_mut().set_source("main.rils", main_src);
    let helper_mod = session
        .project_mut(project_id)
        .unwrap()
        .register("helper", helper_id);
    let main_mod = session
        .project_mut(project_id)
        .unwrap()
        .register("main", main_id);
    let helper_prog = session.sources().parse(helper_id).unwrap();
    let main_prog = session.sources().parse(main_id).unwrap();
    session
        .project_syntax_mut(project_id)
        .unwrap()
        .insert_module(helper_mod, helper_prog);
    session
        .project_syntax_mut(project_id)
        .unwrap()
        .insert_module(main_mod, main_prog);

    let host = rils_host::HostContract::new();
    let first = session.analyze_project_cached(project_id, &host).unwrap();
    assert!(
        first
            .analysis()
            .diagnostics
            .iter()
            .any(|d| d.message == "match arm expects `Result<(), string>`, found `()`"),
        "expected initial mismatch: {:?}",
        first.analysis().diagnostics
    );

    let helper_ok = r#"
pub fn work() {
    let result: Result<(), string> = Ok(());
    result
}
pub struct Runner;
impl Runner {
    pub fn step(&self) {
        let result: Result<(), string> = Ok(());
        result
    }
}
"#;
    session.update_source(
        helper_id,
        "helper.rils",
        helper_ok,
        rils_frontend::ParseCapabilities::USER,
    );
    let helper_prog = session.sources().parse(helper_id).unwrap();
    session
        .project_syntax_mut(project_id)
        .unwrap()
        .insert_module(helper_mod, helper_prog);
    let second = session.analyze_project_cached(project_id, &host).unwrap();
    assert!(
        second.analysis().diagnostics.is_empty(),
        "editing unannotated helper bodies to return Ok(()) should clear diagnostics, got: {:?}",
        second.analysis().diagnostics
    );
}
