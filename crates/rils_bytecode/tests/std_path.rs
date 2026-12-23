use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};

use rils_bytecode::{BytecodeHost, BytecodeModule, StdPermissions, compile};

fn temp_dir(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "rils_std_path_{label}_{}_{}",
        std::process::id(),
        nanos
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn std_path_agrees_across_interpreter_vm_and_reloaded_bytecode() {
    let expected_sep = if cfg!(windows) { "'\\\\'" } else { "'/'" };
    let expected_backslash_is_sep = if cfg!(windows) { "true" } else { "false" };
    let source = format!(
        r#"
use core::path::PathBuf as CorePathBuf;
use std::collections::HashMap;
use std::path::{{self, PathBuf}};

fn take_str(s: &str) -> usize {{
    s.len()
}}

fn run() -> bool {{
// Runtime platform separator helpers.
let sep = path::main_separator();
assert!(sep == {expected_sep});
assert!(path::is_separator('/'));
assert!(path::is_separator('\\') == {expected_backslash_is_sep});
assert!(!path::is_separator('a'));

// Constructors, Default, From<&str>, From<string>, Into<string>, Deref<Target = str>.
let empty = PathBuf::new();
let def: PathBuf = Default::default();
assert!(empty.is_empty());
assert!(empty == def);

let mut p = CorePathBuf::from("src");
p.push("utils");
p.push("parser.rils");
assert!(!p.is_empty());
assert!(p.file_name() == Some("parser.rils"));
assert!(p.file_stem() == Some("parser"));
assert!(p.extension() == Some("rils"));

// Deref<Target = str> coercion & str methods on PathBuf.
let borrowed: &str = &p;
assert!(borrowed == p.as_str());
assert!(take_str(&p) == p.len());
assert!(p.contains("parser.rils"));
assert!(p.ends_with("parser.rils"));
assert!(p.starts_with("src"));
assert!(p.starts_with("src/utils"));
assert!(!p.starts_with("sr"));

// Zero-copy &str borrow returned from file_name / file_stem / extension.
let fname = p.file_name().unwrap();
let fstem = p.file_stem().unwrap();
let fext = p.extension().unwrap();
assert!(fname == "parser.rils");
assert!(fstem == "parser");
assert!(fext == "rils");

// Strip prefix, parent, components, ancestors.
let rel = p.strip_prefix("src").unwrap();
assert!(rel == PathBuf::from("utils/parser.rils"));
assert!(p.strip_prefix("other") == None);

let parent = p.parent().unwrap();
assert!(parent == PathBuf::from("src/utils"));

let comps = p.components();
assert!(comps.len() == 3usize);
assert!(comps[0] == "src");
assert!(comps[1] == "utils");
assert!(comps[2] == "parser.rils");

let ancestors = p.ancestors();
assert!(ancestors.len() == 4usize);
assert!(ancestors[0] == p);
assert!(ancestors[1] == PathBuf::from("src/utils"));
assert!(ancestors[2] == PathBuf::from("src"));
assert!(ancestors[3] == PathBuf::new());

// Immutable derivations: join, with_file_name, with_extension.
let joined = PathBuf::from("alpha").join("beta").join("gamma.txt");
assert!(joined.file_name() == Some("gamma.txt"));
assert!(joined.with_file_name("delta.md").file_name() == Some("delta.md"));
assert!(joined.with_extension("rils").extension() == Some("rils"));
assert!(joined.with_extension("").extension() == None);

// Mutable updates: set_extension, set_file_name, pop, clear.
let mut m = joined.clone();
assert!(m.set_extension("rs"));
assert!(m.extension() == Some("rs"));
m.set_file_name("lib.rils");
assert!(m.file_name() == Some("lib.rils"));
assert!(m.pop());
assert!(m == PathBuf::from("alpha/beta"));
assert!(m.pop());
assert!(m == PathBuf::from("alpha"));
assert!(m.pop());
assert!(m.is_empty());
assert!(!m.pop());

let mut to_clear = PathBuf::from("a/b");
to_clear.clear();
assert!(to_clear.is_empty());

// Component-wise equality, ordering, hashing, Display & Debug.
let norm_a = PathBuf::from("foo/bar");
let norm_b = PathBuf::from("foo//./bar");
assert!(norm_a == norm_b);
assert!(PathBuf::from("a/b") < PathBuf::from("a/c"));
assert!(format!("{{}}", norm_a) == "foo/bar");
assert!(format!("{{:?}}", norm_a) == "\"foo/bar\"");

let mut map: HashMap<PathBuf, i32> = HashMap::new();
map.insert(norm_a, 77);
assert!(map.get_cloned(&norm_b) == Some(77));

// From<string> and Into<string> / into_string.
let owned_src = "hello/world.txt".to_string();
let from_owned = PathBuf::from(owned_src);
let back_string: string = from_owned.clone().into();
assert!(back_string == "hello/world.txt");
assert!(from_owned.into_string() == "hello/world.txt");

// Relative vs absolute checks.
assert!(PathBuf::from("relative/path").is_relative());
assert!(!PathBuf::from("relative/path").is_absolute());
assert!(!PathBuf::from("relative/path").has_root());
assert!(PathBuf::from("/rooted").has_root());

true
}}

run()
"#
    );

    // Must run even with ZERO std host capabilities granted!
    let deny_all = StdPermissions::allow::<[&str; 0], &str>([]).unwrap();
    let mut engine = rils_runtime::Engine::new();
    engine.set_std_permissions(deny_all.clone());
    let interpreted = engine.eval_value(&source).unwrap_or_else(|error| {
        panic!(
            "interpreter rejected std::path:\n{}",
            error.render("std_path.rils", &source)
        )
    });

    let compiled = compile(&source).unwrap_or_else(|error| {
        panic!(
            "compiler rejected std::path:\n{}",
            error.render("std_path.rils", &source)
        )
    });
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();

    // Default sandboxed `BytecodeHost::standard()` has NO host capabilities enabled.
    let vm_value = compiled
        .execute_value()
        .unwrap_or_else(|error| panic!("vm rejected std::path: {error}"));
    let loaded_value = loaded
        .execute_value()
        .unwrap_or_else(|error| panic!("reloaded vm rejected std::path: {error}"));

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", vm_value),
        ("reloaded vm", loaded_value),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }
}

#[test]
fn std_fs_path_queries_work_with_pathbuf_deref_and_respect_fs_capability() {
    let dir = temp_dir("fs_queries");
    let nested_dir = dir.join("sub");
    fs::create_dir_all(&nested_dir).unwrap();
    let file_path = nested_dir.join("note.txt");
    fs::write(&file_path, "hello path").unwrap();

    let dir_literal = dir.to_string_lossy().replace('\\', "\\\\");
    let source = format!(
        r#"
use std::path::PathBuf;

let root = PathBuf::from("{dir_literal}");
let sub = root.join("sub");
let file = sub.join("note.txt");
let missing = sub.join("missing.txt");

assert!(std::fs::is_dir(&root));
assert!(std::fs::is_dir(&sub));
assert!(!std::fs::is_file(&sub));
assert!(std::fs::is_file(&file));
assert!(!std::fs::is_dir(&file));
assert!(!std::fs::is_file(&missing));
assert!(!std::fs::is_dir(&missing));

// Deref<Target = str> passes &PathBuf directly into std::fs::read_to_string and canonicalize.
let content = std::fs::read_to_string(&file).unwrap();
assert!(content == "hello path");

let dot_file = root.join("sub").join(".").join("note.txt");
let canon_a = std::fs::canonicalize(&file).unwrap();
let canon_b = std::fs::canonicalize(&dot_file).unwrap();
assert!(canon_a == canon_b);
assert!(PathBuf::from(&canon_a).is_absolute());
assert!(std::fs::canonicalize(&missing).is_err());

true
"#
    );

    let mut engine = rils_runtime::Engine::new();
    let interpreted = engine.eval_value(&source).unwrap_or_else(|error| {
        panic!(
            "interpreter rejected std::fs path queries:\n{}",
            error.render("std_fs_path.rils", &source)
        )
    });

    let compiled = compile(&source).unwrap_or_else(|error| {
        panic!(
            "compiler rejected std::fs path queries:\n{}",
            error.render("std_fs_path.rils", &source)
        )
    });
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    host.enable_standard_fs().unwrap();

    let vm_value = compiled.execute_value_with_host(&host).unwrap();
    let loaded_value = loaded.execute_value_with_host(&host).unwrap();
    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", vm_value),
        ("reloaded vm", loaded_value),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }

    // Verify std::fs capability gating blocks is_file, is_dir, and canonicalize.
    let deny_fs = StdPermissions::deny(["fs"]).unwrap();
    engine.set_std_permissions(deny_fs.clone());
    let host_deny_fs = BytecodeHost::with_std_permissions(&deny_fs).unwrap();
    for denied in [
        "std::fs::is_file(\"a\")",
        "std::fs::is_dir(\"a\")",
        "std::fs::canonicalize(\"a\")",
        "std::fs::read(\"a\")",
        "std::fs::copy(\"a\", \"b\")",
        "std::fs::remove_dir_all(\"a\")",
    ] {
        let compiled_denied = compile(denied).unwrap();
        let default_err = compiled_denied.execute_value().unwrap_err().to_string();
        assert!(
            default_err.contains("capability `std::fs`") && default_err.contains("not authorized"),
            "default host error for `{denied}`: {default_err}"
        );
        let interp_err = engine.eval_value(denied).unwrap_err().to_string();
        assert!(
            interp_err.contains("capability `std::fs`") && interp_err.contains("not authorized"),
            "interpreter error for `{denied}`: {interp_err}"
        );
        let vm_err = compiled_denied
            .execute_value_with_host(&host_deny_fs)
            .unwrap_err()
            .to_string();
        assert!(
            vm_err.contains("capability `std::fs`") && vm_err.contains("not authorized"),
            "VM error for `{denied}`: {vm_err}"
        );
    }

    // Verify `std::fs::read`, `std::fs::copy`, and `std::fs::remove_dir_all` with `&PathBuf` via Deref.
    let remove_dir_source = format!(
        r#"
use std::path::PathBuf;
let root = PathBuf::from("{dir_literal}");
let target = root.join("sub");
let src_file = target.join("note.txt");
let copied_file = target.join("note-copy.txt");
assert!(std::fs::is_dir(&target));
let bytes = std::fs::read(&src_file).unwrap();
assert!(!bytes.is_empty());
let copied_len = std::fs::copy(&src_file, &copied_file).unwrap();
assert!(copied_len == (bytes.len() as u64));
assert!(std::fs::read(&copied_file).unwrap() == bytes);
std::fs::remove_dir_all(&target).unwrap();
assert!(!std::fs::is_dir(&target));
true
"#
    );
    let mut fresh_engine = rils_runtime::Engine::new();
    assert_eq!(
        fresh_engine
            .eval_value(&remove_dir_source)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    // Recreate and verify VM removal too.
    fs::create_dir_all(&nested_dir).unwrap();
    fs::write(&file_path, "again").unwrap();
    assert_eq!(
        compile(&remove_dir_source)
            .unwrap()
            .execute_value_with_host(&host)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn env_platform_metadata_current_exe_and_syntax_ergonomics_agree_across_backends() {
    let source = format!(
        r#"
use std::env;
use std::path::PathBuf;

// Trailing commas in function, trait method, and fn-type parameter lists.
trait Adder {{
    fn combine(
        &self,
        delta: i32,
    ) -> i32;
}}

struct Counter {{
    base: i32,
}}

impl Adder for Counter {{
    fn combine(
        &self,
        delta: i32,
    ) -> i32 {{
        self.base + delta
    }}
}}

fn apply(
    value: i32,
    func: fn(
        i32,
    ) -> i32,
) -> i32 {{
    func(value)
}}

fn inc(x: i32,) -> i32 {{
    x + 1
}}

// Bare `return`, `break`, and `continue` in `match` arms.
fn match_return(opt: Option<i32>) -> i32 {{
    let v = match opt {{
        Some(n) => n,
        None => return -1,
    }};
    v * 2
}}

fn match_loop_control() -> i32 {{
    let mut sum = 0;
    let mut i = 0;
    loop {{
        i = i + 1;
        let step = match i {{
            2 => continue,
            5 => break,
            other => other,
        }};
        sum = sum + step;
    }}
    sum
}}

fn run() -> bool {{
    let c = Counter {{ base: 10 }};
    assert!(c.combine(5) == 15);
    assert!(apply(41, inc) == 42);
    assert!(match_return(Some(21)) == 42);
    assert!(match_return(None) == -1);
    assert!(match_loop_control() == (1 + 3 + 4));

    // Runtime platform metadata works in sandboxed hosts and matches executing OS/arch.
    assert!(env::os() == "{os}");
    assert!(env::family() == "{family}");
    assert!(env::arch() == "{arch}");
    assert!(env::exe_suffix() == "{exe_suffix}");
    assert!(env::dll_prefix() == "{dll_prefix}");
    assert!(env::dll_suffix() == "{dll_suffix}");
    assert!(env::dll_extension() == "{dll_extension}");

    // PathBuf compiles cleanly when passed to Command::current_dir (without spawning).
    let _dir = PathBuf::from(".");
    true
}}

run()
"#,
        os = std::env::consts::OS,
        family = std::env::consts::FAMILY,
        arch = std::env::consts::ARCH,
        exe_suffix = std::env::consts::EXE_SUFFIX,
        dll_prefix = std::env::consts::DLL_PREFIX,
        dll_suffix = std::env::consts::DLL_SUFFIX,
        dll_extension = std::env::consts::DLL_EXTENSION,
    );

    // Must run even with ZERO std capabilities allowed.
    let deny_all = StdPermissions::allow::<[&str; 0], &str>([]).unwrap();
    let mut engine = rils_runtime::Engine::new();
    engine.set_std_permissions(deny_all);
    let interp = engine.eval_value(&source).unwrap();
    let compiled = compile(&source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let vm = compiled.execute_value().unwrap();
    let reloaded = loaded.execute_value().unwrap();
    for (backend, value) in [("interp", interp), ("vm", vm), ("reloaded", reloaded)] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }

    // `std::env::current_exe()` requires `std::env`, returns a valid absolute path when enabled.
    let exe_source = r#"
use std::path::PathBuf;
let exe = std::env::current_exe().unwrap();
PathBuf::from(&exe).is_absolute()
"#;
    let compiled_exe = compile(exe_source).unwrap();
    let denied_err = compiled_exe.execute_value().unwrap_err().to_string();
    assert!(
        denied_err.contains("capability `std::env`") && denied_err.contains("not authorized"),
        "{denied_err}"
    );
    let mut host = BytecodeHost::standard();
    host.enable_standard_env().unwrap();
    let mut open_engine = rils_runtime::Engine::new();
    assert_eq!(
        open_engine
            .eval_value(exe_source)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    assert_eq!(
        compiled_exe
            .execute_value_with_host(&host)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );

    // `std::process::Command::current_dir(&path_buf)` accepts `&PathBuf` in BOTH interpreter & VM.
    let cmd_dir_source = r#"
use std::path::PathBuf;
use std::process::Command;
let dir = PathBuf::from(".");
let mut cmd = Command::new("rils");
cmd.current_dir(&dir);
cmd.get_program() == "rils"
"#;
    let mut proc_host = BytecodeHost::standard();
    proc_host.enable_standard_process().unwrap();
    let mut proc_engine = rils_runtime::Engine::new();
    assert_eq!(
        proc_engine
            .eval_value(cmd_dir_source)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    assert_eq!(
        compile(cmd_dir_source)
            .unwrap()
            .execute_value_with_host(&proc_host)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
}
