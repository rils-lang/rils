use super::{HostContract, completion_named, json, position, test_server};

#[test]
fn self_record_literal_completes_fields_and_supports_field_hover_and_definition() {
    let source = concat!(
        "struct Test {\n",
        "    name: i32,\n",
        "    missing: i32,\n",
        "}\n",
        "impl Test {\n",
        "    pub fn build(missing: i32) -> Self {\n",
        "        Self {\n",
        "            missing: missing,\n",
        "            name: 1,\n",
        "        }\n",
        "    }\n",
        "}\n",
    );
    let uri = "file:///self-record-hover.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );

    // Hovering the field name `missing` inside `Self { missing: missing, ... }` resolves the struct field.
    let field_use_offset = source.find("missing: missing").unwrap() + 1;
    let [field_line, field_char] = position(source, field_use_offset);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": field_line, "character": field_char }
        }))
        .expect("hover on field inside Self literal");
    let hover_text = hover["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_text.contains("missing: i32"),
        "expected field hover for `missing`, got: {hover}"
    );

    // Goto-definition on `missing` inside `Self { missing: ... }` jumps to the `struct Test` field.
    let field_def_offset = source.find("missing: i32").unwrap();
    let [def_line, _] = position(source, field_def_offset);
    let definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": field_line, "character": field_char }
            }),
            false,
        )
        .expect("definition on field inside Self literal");
    assert_eq!(definition["range"]["start"]["line"], def_line);

    // Hovering the `pub fn build` method includes `pub fn` in its signature detail.
    let method_offset = source.find("fn build").unwrap() + 3;
    let [method_line, method_char] = position(source, method_offset);
    let method_hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": method_line, "character": method_char }
        }))
        .expect("hover on pub impl method");
    let method_hover_text = method_hover["contents"]["value"].as_str().unwrap_or("");
    assert!(
        method_hover_text.contains("pub fn build"),
        "expected `pub fn build` in hover, got: {method_hover}"
    );

    // Incomplete `Self { ... }` field completion offers missing fields and omits already-filled fields.
    let incomplete = concat!(
        "struct Test<T> {\n",
        "    name: T,\n",
        "    missing: i32,\n",
        "}\n",
        "impl<T> Test<T> {\n",
        "    pub fn build(name: T) -> Self {\n",
        "        Self {\n",
        "            name: name,\n",
        "            \n",
        "        }\n",
        "    }\n",
        "}\n",
    );
    let incomplete_uri = "file:///self-record-completion.rils".to_owned();
    let incomplete_server = test_server(&incomplete_uri, incomplete, HostContract::new());
    let slot_offset = incomplete.find("            \n").unwrap() + "            ".len();
    let [slot_line, slot_char] = position(incomplete, slot_offset);
    let items = incomplete_server
        .completion(&json!({
            "textDocument": { "uri": incomplete_uri },
            "position": { "line": slot_line, "character": slot_char }
        }))
        .unwrap();
    let arr = items.as_array().unwrap();
    assert!(
        arr.iter().any(|item| completion_named(item, "missing")),
        "expected `missing` in Self {{ }} completion, got: {items}"
    );
    assert!(
        !arr.iter().any(|item| completion_named(item, "name")),
        "already-assigned field `name` should be omitted, got: {items}"
    );

    // `Self::Variant { ... }` record variant field completion and `Self::` associated completion
    // work inside both inherent `impl` and `impl Trait for Target`.
    let enum_source = concat!(
        "trait Maker { fn make() -> Self; }\n",
        "enum Shape {\n",
        "    Rect { width: i32, height: i32 },\n",
        "    Empty,\n",
        "}\n",
        "impl Shape {\n",
        "    pub fn unit() -> Self { Self::Empty }\n",
        "    fn probe() -> Self {\n",
        "        let _ = Self::\n",
        "    }\n",
        "}\n",
        "impl Maker for Shape {\n",
        "    fn make() -> Self {\n",
        "        Self::Rect {\n",
        "            width: 1,\n",
        "            \n",
        "        }\n",
        "    }\n",
        "}\n",
    );
    let enum_uri = "file:///self-enum-completion.rils".to_owned();
    let enum_server = test_server(&enum_uri, enum_source, HostContract::new());

    let path_offset = enum_source.find("Self::\n").unwrap() + "Self::".len();
    let [path_line, path_char] = position(enum_source, path_offset);
    let path_items = enum_server
        .completion(&json!({
            "textDocument": { "uri": enum_uri },
            "position": { "line": path_line, "character": path_char }
        }))
        .unwrap();
    let path_arr = path_items.as_array().unwrap();
    for expected in ["Rect", "Empty", "unit", "probe"] {
        assert!(
            path_arr.iter().any(|item| completion_named(item, expected)),
            "expected `Self::{expected}` completion, got: {path_items}"
        );
    }

    let variant_slot = enum_source.find("            \n        }").unwrap() + "            ".len();
    let [var_line, var_char] = position(enum_source, variant_slot);
    let variant_items = enum_server
        .completion(&json!({
            "textDocument": { "uri": enum_uri },
            "position": { "line": var_line, "character": var_char }
        }))
        .unwrap();
    let var_arr = variant_items.as_array().unwrap();
    assert!(
        var_arr.iter().any(|item| completion_named(item, "height")),
        "expected `height` in `Self::Rect {{ }}` completion, got: {variant_items}"
    );
    assert!(
        !var_arr.iter().any(|item| completion_named(item, "width")),
        "already-assigned `width` should be omitted, got: {variant_items}"
    );
}

#[test]
fn inherent_method_visibility_filters_dot_and_path_completion_across_modules() {
    let source = concat!(
        "mod inner {\n",
        "    pub struct Boxed { pub value: i32 }\n",
        "    impl Boxed {\n",
        "        pub fn open(v: i32) -> Self { Self { value: v } }\n",
        "        pub(crate) fn crate_fn(&self) -> i32 { self.value }\n",
        "        fn secret(&self) -> i32 { self.value }\n",
        "        fn secret_ctor() -> Self { Self { value: 0 } }\n",
        "    }\n",
        "    fn inside(b: Boxed) {\n",
        "        let _ = b.secret();\n",
        "    }\n",
        "}\n",
        "fn outside(b: inner::Boxed) {\n",
        "    let _ = inner::Boxed::open(1);\n",
        "    let _ = b.crate_fn();\n",
        "}\n",
    );
    let uri = "file:///impl-visibility-completion.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );

    // Outside `inner`, `inner::Boxed::` offers `open` and `crate_fn`, but hides `secret` / `secret_ctor`.
    let path_pos = source.find("inner::Boxed::open").unwrap() + "inner::Boxed::".len();
    let [path_line, path_char] = position(source, path_pos);
    let path_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": path_line, "character": path_char }
        }))
        .unwrap();
    let path_arr = path_items.as_array().unwrap();
    assert!(path_arr.iter().any(|item| completion_named(item, "open")));
    assert!(
        path_arr
            .iter()
            .any(|item| completion_named(item, "crate_fn"))
    );
    assert!(
        !path_arr.iter().any(|item| completion_named(item, "secret")),
        "private method `secret` must be hidden outside module: {path_items}"
    );
    assert!(
        !path_arr
            .iter()
            .any(|item| completion_named(item, "secret_ctor")),
        "private associated fn `secret_ctor` must be hidden outside module: {path_items}"
    );

    // Outside `inner`, `b.` offers `crate_fn` and hides `secret`.
    let dot_pos = source.find("b.crate_fn").unwrap() + "b.".len();
    let [dot_line, dot_char] = position(source, dot_pos);
    let dot_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": dot_line, "character": dot_char }
        }))
        .unwrap();
    let dot_arr = dot_items.as_array().unwrap();
    assert!(
        dot_arr
            .iter()
            .any(|item| completion_named(item, "crate_fn"))
    );
    assert!(
        !dot_arr.iter().any(|item| completion_named(item, "secret")),
        "private method `secret` must be hidden from dot completion outside module: {dot_items}"
    );

    // Inside `inner`, `b.` DOES offer `secret`.
    let inner_dot_pos = source.find("b.secret").unwrap() + "b.".len();
    let [inner_line, inner_char] = position(source, inner_dot_pos);
    let inner_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": inner_line, "character": inner_char }
        }))
        .unwrap();
    let inner_arr = inner_items.as_array().unwrap();
    assert!(
        inner_arr
            .iter()
            .any(|item| completion_named(item, "secret")),
        "private method `secret` should be visible inside declaring module: {inner_items}"
    );
}

#[test]
fn std_env_module_and_var_error_complete_and_hover() {
    let source = concat!(
        "use std::env;\n",
        "fn probe() {\n",
        "    let _a = std::env::args();\n",
        "    let _v = env::var(\"HOME\");\n",
        "    let _e = std::env::VarError::NotPresent;\n",
        "}\n",
    );
    let uri = "file:///std-env-completion.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );

    // `std::env::` completion.
    let std_env_pos = source.find("std::env::args").unwrap() + "std::env::".len();
    let [l1, c1] = position(source, std_env_pos);
    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l1, "character": c1 }
        }))
        .unwrap();
    let arr = items.as_array().unwrap();
    for expected in ["args", "var", "vars", "current_dir", "temp_dir", "VarError"] {
        assert!(
            arr.iter().any(|item| completion_named(item, expected)),
            "missing `std::env::{expected}` in completion: {items}"
        );
    }

    // Imported `env::` completion.
    let env_pos = source.find("env::var").unwrap() + "env::".len();
    let [l2, c2] = position(source, env_pos);
    let imported_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l2, "character": c2 }
        }))
        .unwrap();
    let imported_arr = imported_items.as_array().unwrap();
    for expected in ["args", "var", "vars", "current_dir", "temp_dir", "VarError"] {
        assert!(
            imported_arr
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing imported `env::{expected}` in completion: {imported_items}"
        );
    }

    // `std::env::VarError::` variant completion.
    let err_pos = source.find("VarError::NotPresent").unwrap() + "VarError::".len();
    let [l3, c3] = position(source, err_pos);
    let err_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l3, "character": c3 }
        }))
        .unwrap();
    let err_arr = err_items.as_array().unwrap();
    for expected in ["NotPresent", "NotUnicode"] {
        assert!(
            err_arr.iter().any(|item| completion_named(item, expected)),
            "missing `VarError::{expected}`: {err_items}"
        );
    }

    // Hover on `std::env` shows module documentation.
    let mod_pos = source.find("std::env::args").unwrap() + "std::".len() + 1;
    let [lm, cm] = position(source, mod_pos);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": lm, "character": cm }
        }))
        .expect("hover on std::env");
    let hover_text = hover["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_text.contains("std::env"),
        "expected `std::env` module hover, got: {hover}"
    );
}

#[test]
fn std_process_module_types_methods_and_utf8_helpers_complete_and_hover() {
    let source = concat!(
        "use std::process::{self, Command, Stdio};\n",
        "fn probe() {\n",
        "    let _pid = std::process::id();\n",
        "    let mut cmd = Command::new(\"echo\");\n",
        "    cmd.arg(\"hi\").stdout(Stdio::Piped);\n",
        "    let _s = string::from_utf8_lossy(&[65u8]);\n",
        "    if let Ok(out) = cmd.output() {\n",
        "        let _ok = out.status.success();\n",
        "        let _txt = string::from_utf8(out.stdout);\n",
        "    }\n",
        "    if let Ok(mut child) = cmd.spawn() {\n",
        "        let _cid = child.id();\n",
        "    }\n",
        "}\n",
    );
    let uri = "file:///std-process-completion.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );

    // `std::process::` completion.
    let proc_pos = source.find("std::process::id").unwrap() + "std::process::".len();
    let [l1, c1] = position(source, proc_pos);
    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l1, "character": c1 }
        }))
        .unwrap();
    let arr = items.as_array().unwrap();
    for expected in [
        "id",
        "exit",
        "abort",
        "Command",
        "Child",
        "ExitStatus",
        "Output",
        "Stdio",
    ] {
        assert!(
            arr.iter().any(|item| completion_named(item, expected)),
            "missing `std::process::{expected}` in completion: {items}"
        );
    }

    // `cmd.` member completion.
    let cmd_pos = source.find("cmd.arg").unwrap() + "cmd.".len();
    let [l2, c2] = position(source, cmd_pos);
    let cmd_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l2, "character": c2 }
        }))
        .unwrap();
    let cmd_arr = cmd_items.as_array().unwrap();
    for expected in [
        "arg", "args", "env", "stdin", "stdout", "stderr", "spawn", "status", "output",
    ] {
        assert!(
            cmd_arr.iter().any(|item| completion_named(item, expected)),
            "missing `Command::{expected}` in completion: {cmd_items}"
        );
    }

    // `child.` member completion.
    let child_pos = source.find("child.id").unwrap() + "child.".len();
    let [l3, c3] = position(source, child_pos);
    let child_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l3, "character": c3 }
        }))
        .unwrap();
    let child_arr = child_items.as_array().unwrap();
    for expected in [
        "id",
        "wait",
        "try_wait",
        "wait_with_output",
        "kill",
        "write_stdin",
        "write_stdin_str",
        "close_stdin",
        "read_stdout",
        "read_stderr",
    ] {
        assert!(
            child_arr
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `Child::{expected}` in completion: {child_items}"
        );
    }

    // Hover on `std::process` shows module documentation.
    let mod_pos = source.find("std::process::id").unwrap() + "std::".len() + 2;
    let [lm, cm] = position(source, mod_pos);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": lm, "character": cm }
        }))
        .expect("hover on std::process");
    let hover_text = hover["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_text.contains("std::process"),
        "expected `std::process` module hover, got: {hover}"
    );
}

#[test]
fn std_time_and_core_time_complete_and_hover() {
    let source = concat!(
        "use core::time::Duration;\n",
        "use std::time::{Instant, SystemTime};\n",
        "fn probe() {\n",
        "    let d = Duration::from_millis(10u64);\n",
        "    let _ms = d.as_millis();\n",
        "    let t = std::time::Instant::now();\n",
        "    let _el = t.elapsed();\n",
        "    let s = SystemTime::now();\n",
        "    let _since = s.duration_since(SystemTime::unix_epoch());\n",
        "    std::time::sleep(d);\n",
        "}\n",
    );
    let uri = "file:///std-time-completion.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );

    // `std::time::` completion.
    let time_pos = source.find("std::time::Instant").unwrap() + "std::time::".len();
    let [l1, c1] = position(source, time_pos);
    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l1, "character": c1 }
        }))
        .unwrap();
    let arr = items.as_array().unwrap();
    for expected in [
        "Duration",
        "Instant",
        "SystemTime",
        "SystemTimeError",
        "sleep",
    ] {
        assert!(
            arr.iter().any(|item| completion_named(item, expected)),
            "missing `std::time::{expected}` in completion: {items}"
        );
    }

    // `d.` member completion on Duration.
    let dur_pos = source.find("d.as_millis").unwrap() + "d.".len();
    let [l2, c2] = position(source, dur_pos);
    let dur_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l2, "character": c2 }
        }))
        .unwrap();
    let dur_arr = dur_items.as_array().unwrap();
    for expected in [
        "as_secs",
        "as_millis",
        "as_nanos",
        "as_secs_f64",
        "checked_add",
        "saturating_sub",
    ] {
        assert!(
            dur_arr.iter().any(|item| completion_named(item, expected)),
            "missing `Duration::{expected}` in completion: {dur_items}"
        );
    }

    // Hover on `std::time` shows module documentation.
    let mod_pos = source.find("std::time::sleep").unwrap() + "std::".len() + 1;
    let [lm, cm] = position(source, mod_pos);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": lm, "character": cm }
        }))
        .expect("hover on std::time");
    let hover_text = hover["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_text.contains("std::time"),
        "expected `std::time` module hover, got: {hover}"
    );
}

#[test]
fn std_path_and_core_path_complete_deref_and_hover() {
    let source = concat!(
        "use std::path::PathBuf;\n",
        "fn probe() -> Result<string, std::io::Error> {\n",
        "    let _sep = std::path::main_separator();\n",
        "    let _ok = std::path::is_separator('/');\n",
        "    let p = PathBuf::from(\"src\").join(\"main.rils\");\n",
        "    let _ext = p.extension();\n",
        "    let _has = p.contains(\"main\");\n",
        "    let _is_f = std::fs::is_file(&p);\n",
        "    let _is_d = std::fs::is_dir(&p);\n",
        "    std::fs::canonicalize(&p)\n",
        "}\n",
    );
    let uri = "file:///std-path-completion.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );

    // `std::path::` completion.
    let path_pos = source.find("std::path::main_separator").unwrap() + "std::path::".len();
    let [l1, c1] = position(source, path_pos);
    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l1, "character": c1 }
        }))
        .unwrap();
    let arr = items.as_array().unwrap();
    for expected in ["PathBuf", "main_separator", "is_separator"] {
        assert!(
            arr.iter().any(|item| completion_named(item, expected)),
            "missing `std::path::{expected}` in completion: {items}"
        );
    }

    // `p.` member completion includes both PathBuf inherent methods and Deref<Target = str> methods.
    let member_pos = source.find("p.extension").unwrap() + "p.".len();
    let [l2, c2] = position(source, member_pos);
    let member_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": l2, "character": c2 }
        }))
        .unwrap();
    let member_arr = member_items.as_array().unwrap();
    for expected in [
        "as_str",
        "push",
        "pop",
        "join",
        "parent",
        "file_name",
        "file_stem",
        "extension",
        "strip_prefix",
        "components",
        "ancestors",
        "contains",
    ] {
        assert!(
            member_arr
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `PathBuf::{expected}` in completion: {member_items}"
        );
    }

    // Hover on `std::path` shows module documentation.
    let mod_pos = source.find("std::path::main_separator").unwrap() + "std::".len() + 1;
    let [lm, cm] = position(source, mod_pos);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": lm, "character": cm }
        }))
        .expect("hover on std::path");
    let hover_text = hover["contents"]["value"].as_str().unwrap_or("");
    assert!(
        hover_text.contains("mod path") && hover_text.contains("PathBuf"),
        "expected `std::path` module hover, got: {hover}"
    );
}

#[test]
fn analyzer_diagnoses_forward_inferred_unit_return_in_match_arm() {
    let source = concat!(
        "struct Config { term: string }\n",
        "impl Config {\n",
        "    pub fn grep(&self, res: Result<string, string>) -> Result<(), string> {\n",
        "        match res {\n",
        "            Ok(content) => run_grep_content(&self.term, content),\n",
        "            Err(err) => Err(err),\n",
        "        }\n",
        "    }\n",
        "}\n",
        "fn run_grep_content(term: &str, content: string) {\n",
        "    let _ = (term, content);\n",
        "}\n",
    );
    let uri = "file:///forward-inferred-match-mismatch.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let published = super::diagnostics(source, &server.documents[&uri].analysis);
    let call_start = source
        .find("run_grep_content(&self.term, content)")
        .unwrap();
    let call_end = call_start + "run_grep_content(&self.term, content)".len();
    let [start_line, start_char] = position(source, call_start);
    let [end_line, end_char] = position(source, call_end);
    assert!(
        published.iter().any(|diag| {
            diag["message"].as_str() == Some("match arm expects `Result<(), string>`, found `()`")
                && diag["range"]["start"]["line"] == start_line
                && diag["range"]["start"]["character"] == start_char
                && diag["range"]["end"]["line"] == end_line
                && diag["range"]["end"]["character"] == end_char
        }),
        "expected precise match arm mismatch diagnostic, got: {published:?}"
    );
}
