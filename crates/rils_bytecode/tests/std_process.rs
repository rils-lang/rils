use rils_bytecode::{BytecodeHost, BytecodeModule, StdPermissions, compile};

#[cfg(windows)]
fn process_test_source(temp_dir: &str) -> String {
    let escaped_dir = temp_dir.replace('\\', "\\\\");
    format!(
        r#"
use std::collections::HashMap;
use std::io::ErrorKind;
use std::process::{{self, Command, ExitStatus, Output, Stdio}};

let pid = process::id();
assert!(pid > 0u32);

// Stdio enum variants + Rust-style constructor helpers + Copy/Clone/Eq/Hash.
let s_inherit = Stdio::inherit();
let s_piped = Stdio::piped();
let s_null = Stdio::null();
let s_piped_copy = s_piped;
assert!(s_inherit == Stdio::Inherit);
assert!(s_piped == Stdio::Piped);
assert!(s_piped_copy == Stdio::Piped);
assert!(s_null == Stdio::Null);
assert!(s_piped != s_null);
let mut stdio_map: HashMap<Stdio, i32> = HashMap::new();
stdio_map.insert(Stdio::Piped, 10);
stdio_map.insert(Stdio::Null, 20);
assert!(stdio_map.get_cloned(&Stdio::piped()) == Some(10));
assert!(stdio_map.get_cloned(&Stdio::null()) == Some(20));

// Command builder: chained & statement style, get_program, arg, args, output().
let mut cmd = Command::new("cmd");
assert!(cmd.get_program() == "cmd");
cmd.arg("/C").args(&["echo hello-stdout & echo hello-stderr 1>&2"]);
let out = cmd.output().unwrap();
assert!(out.status.success());
assert!(out.status.code() == Some(0));
let stdout_str = string::from_utf8(out.stdout.clone()).unwrap();
let stderr_str = string::from_utf8_lossy(&out.stderr);
assert!(stdout_str.contains("hello-stdout"));
assert!(stderr_str.contains("hello-stderr"));
assert!(!format!("{{}}", out.status).is_empty());
assert!(!format!("{{:?}}", out.status).is_empty());
assert!(!format!("{{:?}}", out).is_empty());

// ExitStatus Clone/Eq/Hash + non-zero exit code via status().
let status_fail = Command::new("cmd")
    .args(&["/C", "exit 7"])
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .status()
    .unwrap();
assert!(!status_fail.success());
assert!(status_fail.code() == Some(7));
assert!(status_fail != out.status);
let status_clone = status_fail.clone();
assert!(status_clone == status_fail);
let mut status_map: HashMap<ExitStatus, i32> = HashMap::new();
status_map.insert(out.status.clone(), 1);
status_map.insert(status_fail, 7);
assert!(status_map.get_cloned(&status_clone) == Some(7));

// env(), env_remove(), and current_dir().
let env_out = Command::new("cmd")
    .args(&["/C", "echo %RILS_PROC_KEEP%:%RILS_PROC_DROP%"])
    .env("RILS_PROC_KEEP", "present_val")
    .env("RILS_PROC_DROP", "temp_val")
    .env_remove("RILS_PROC_DROP")
    .output()
    .unwrap();
assert!(env_out.status.success());
let env_text = string::from_utf8_lossy(&env_out.stdout);
assert!(env_text.contains("present_val:"));
assert!(!env_text.contains("temp_val"));

let dir_out = Command::new("cmd")
    .args(&["/C", "cd"])
    .current_dir("{escaped_dir}")
    .output()
    .unwrap();
assert!(dir_out.status.success());
let dir_text = string::from_utf8_lossy(&dir_out.stdout);
assert!(dir_text.trim().ends_with("rils_proc_cwd_probe"));

// spawn() + write_stdin_str() + close_stdin() + wait_with_output().
let mut pipe_child = Command::new("findstr")
    .arg("^")
    .stdin(Stdio::Piped)
    .stdout(Stdio::Piped)
    .stderr(Stdio::Piped)
    .spawn()
    .unwrap();
assert!(pipe_child.id() > 0u32);
pipe_child.write_stdin_str("line-one\n").unwrap();
let extra_bytes: Vec<u8> = vec![108u8, 105u8, 110u8, 101u8, 45u8, 50u8, 10u8];
pipe_child.write_stdin(&extra_bytes).unwrap();
pipe_child.close_stdin();
let pipe_out: Output = pipe_child.wait_with_output().unwrap();
assert!(pipe_out.status.success());
let pipe_text = string::from_utf8(pipe_out.stdout).unwrap();
assert!(pipe_text.contains("line-one"));
assert!(pipe_text.contains("line-2"));

// spawn() + read_stdout() + read_stderr() + wait().
let mut rw_child = Command::new("cmd")
    .args(&["/C", "echo out-stream & echo err-stream 1>&2"])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
let out_bytes = rw_child.read_stdout().unwrap();
let err_bytes = rw_child.read_stderr().unwrap();
let rw_status = rw_child.wait().unwrap();
assert!(rw_status.success());
assert!(string::from_utf8(out_bytes).unwrap().contains("out-stream"));
assert!(string::from_utf8(err_bytes).unwrap().contains("err-stream"));

// spawn() + try_wait() (running) + kill() + wait().
let mut kill_child = Command::new("findstr")
    .arg("^")
    .stdin(Stdio::Piped)
    .stdout(Stdio::Null)
    .stderr(Stdio::Null)
    .spawn()
    .unwrap();
assert!(kill_child.try_wait().unwrap() == None);
kill_child.kill().unwrap();
let killed_status = kill_child.wait().unwrap();
assert!(!killed_status.success());

// string::from_utf8 error path + string::from_utf8_lossy replacement.
let invalid: Vec<u8> = vec![0x61u8, 0xFFu8, 0x62u8];
let lossy = string::from_utf8_lossy(&invalid);
assert!(lossy.starts_with("a"));
assert!(lossy.ends_with("b"));
assert!(lossy != "ab");
let utf8_err = string::from_utf8(invalid).unwrap_err();
assert!(match utf8_err.kind {{ ErrorKind::InvalidData => true, _ => false }});

// Spawning a non-existent binary returns Err(std::io::Error) rather than crashing.
let missing_err = Command::new("__rils_nonexistent_binary_99999__").output();
assert!(missing_err.is_err());

true
"#
    )
}

#[cfg(not(windows))]
fn process_test_source(temp_dir: &str) -> String {
    format!(
        r#"
use std::collections::HashMap;
use std::io::ErrorKind;
use std::process::{{self, Command, ExitStatus, Output, Stdio}};

let pid = process::id();
assert!(pid > 0u32);

let s_inherit = Stdio::inherit();
let s_piped = Stdio::piped();
let s_null = Stdio::null();
let s_piped_copy = s_piped;
assert!(s_inherit == Stdio::Inherit);
assert!(s_piped == Stdio::Piped);
assert!(s_piped_copy == Stdio::Piped);
assert!(s_null == Stdio::Null);
assert!(s_piped != s_null);
let mut stdio_map: HashMap<Stdio, i32> = HashMap::new();
stdio_map.insert(Stdio::Piped, 10);
stdio_map.insert(Stdio::Null, 20);
assert!(stdio_map.get_cloned(&Stdio::piped()) == Some(10));
assert!(stdio_map.get_cloned(&Stdio::null()) == Some(20));

let mut cmd = Command::new("sh");
assert!(cmd.get_program() == "sh");
cmd.arg("-c").args(&["echo hello-stdout; echo hello-stderr >&2"]);
let out = cmd.output().unwrap();
assert!(out.status.success());
assert!(out.status.code() == Some(0));
let stdout_str = string::from_utf8(out.stdout.clone()).unwrap();
let stderr_str = string::from_utf8_lossy(&out.stderr);
assert!(stdout_str.contains("hello-stdout"));
assert!(stderr_str.contains("hello-stderr"));
assert!(!format!("{{}}", out.status).is_empty());
assert!(!format!("{{:?}}", out.status).is_empty());
assert!(!format!("{{:?}}", out).is_empty());

let status_fail = Command::new("sh")
    .args(&["-c", "exit 7"])
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .status()
    .unwrap();
assert!(!status_fail.success());
assert!(status_fail.code() == Some(7));
assert!(status_fail != out.status);
let status_clone = status_fail.clone();
assert!(status_clone == status_fail);
let mut status_map: HashMap<ExitStatus, i32> = HashMap::new();
status_map.insert(out.status.clone(), 1);
status_map.insert(status_fail, 7);
assert!(status_map.get_cloned(&status_clone) == Some(7));

let env_out = Command::new("sh")
    .args(&["-c", "printf '%s|%s' \"$RILS_PROC_KEEP\" \"$RILS_PROC_DROP\""])
    .env("RILS_PROC_KEEP", "present_val")
    .env("RILS_PROC_DROP", "temp_val")
    .env_remove("RILS_PROC_DROP")
    .output()
    .unwrap();
assert!(env_out.status.success());
let env_text = string::from_utf8_lossy(&env_out.stdout);
assert!(env_text == "present_val|");

let clear_out = Command::new("sh")
    .args(&["-c", "printf '%s' \"$RILS_PROC_ONLY\""])
    .env_clear()
    .env("RILS_PROC_ONLY", "clean")
    .output()
    .unwrap();
assert!(clear_out.status.success());
assert!(string::from_utf8(clear_out.stdout).unwrap() == "clean");

let dir_out = Command::new("sh")
    .args(&["-c", "pwd"])
    .current_dir("{temp_dir}")
    .output()
    .unwrap();
assert!(dir_out.status.success());
let dir_text = string::from_utf8_lossy(&dir_out.stdout);
assert!(dir_text.trim().ends_with("rils_proc_cwd_probe"));

let mut pipe_child = Command::new("cat")
    .stdin(Stdio::Piped)
    .stdout(Stdio::Piped)
    .stderr(Stdio::Piped)
    .spawn()
    .unwrap();
assert!(pipe_child.id() > 0u32);
pipe_child.write_stdin_str("line-one\n").unwrap();
let extra_bytes: Vec<u8> = vec![108u8, 105u8, 110u8, 101u8, 45u8, 50u8, 10u8];
pipe_child.write_stdin(&extra_bytes).unwrap();
pipe_child.close_stdin();
let pipe_out: Output = pipe_child.wait_with_output().unwrap();
assert!(pipe_out.status.success());
let pipe_text = string::from_utf8(pipe_out.stdout).unwrap();
assert!(pipe_text == "line-one\nline-2\n");

let mut rw_child = Command::new("sh")
    .args(&["-c", "echo out-stream; echo err-stream >&2"])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
let out_bytes = rw_child.read_stdout().unwrap();
let err_bytes = rw_child.read_stderr().unwrap();
let rw_status = rw_child.wait().unwrap();
assert!(rw_status.success());
assert!(string::from_utf8(out_bytes).unwrap().contains("out-stream"));
assert!(string::from_utf8(err_bytes).unwrap().contains("err-stream"));

let mut kill_child = Command::new("cat")
    .stdin(Stdio::Piped)
    .stdout(Stdio::Null)
    .stderr(Stdio::Null)
    .spawn()
    .unwrap();
assert!(kill_child.try_wait().unwrap() == None);
kill_child.kill().unwrap();
let killed_status = kill_child.wait().unwrap();
assert!(!killed_status.success());

let invalid: Vec<u8> = vec![0x61u8, 0xFFu8, 0x62u8];
let lossy = string::from_utf8_lossy(&invalid);
assert!(lossy.starts_with("a"));
assert!(lossy.ends_with("b"));
assert!(lossy != "ab");
let utf8_err = string::from_utf8(invalid).unwrap_err();
assert!(match utf8_err.kind {{ ErrorKind::InvalidData => true, _ => false }});

let missing_err = Command::new("__rils_nonexistent_binary_99999__").output();
assert!(missing_err.is_err());

true
"#
    )
}

#[test]
fn std_process_agrees_across_interpreter_vm_and_reloaded_bytecode() {
    let cwd_probe = std::env::temp_dir()
        .join(format!("rils_proc_test_{}", std::process::id()))
        .join("rils_proc_cwd_probe");
    std::fs::create_dir_all(&cwd_probe).unwrap();
    let source = process_test_source(cwd_probe.to_str().unwrap());

    let mut engine = rils_runtime::Engine::new();
    let interpreted = engine.eval_value(&source).unwrap_or_else(|error| {
        panic!(
            "interpreter rejected std::process:\n{}",
            error.render("std_process.rils", &source)
        )
    });

    let compiled = compile(&source).unwrap_or_else(|error| {
        panic!(
            "compiler rejected std::process:\n{}",
            error.render("std_process.rils", &source)
        )
    });
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();

    let mut host = BytecodeHost::standard();
    host.enable_standard_process().unwrap();

    let vm_value = compiled
        .execute_value_with_host(&host)
        .unwrap_or_else(|error| panic!("vm rejected std::process: {error}"));
    let loaded_value = loaded
        .execute_value_with_host(&host)
        .unwrap_or_else(|error| panic!("reloaded vm rejected std::process: {error}"));

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", vm_value),
        ("reloaded vm", loaded_value),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }

    let _ = std::fs::remove_dir_all(cwd_probe.parent().unwrap());
}

#[test]
fn std_process_exit_and_abort_stop_execution_with_structured_exit_codes() {
    let cases = [
        (
            "std::process::exit(0); assert!(false, \"must not run after exit\");",
            0,
        ),
        (
            "std::process::exit(42); assert!(false, \"must not run after exit\");",
            42,
        ),
        (
            "std::process::abort(); assert!(false, \"must not run after abort\");",
            134,
        ),
    ];

    let mut host = BytecodeHost::standard();
    host.enable_standard_process().unwrap();

    for (source, expected_code) in cases {
        let mut engine = rils_runtime::Engine::new();
        let interp_err = engine
            .eval_value(source)
            .expect_err("exit/abort must terminate interpreter cleanly");
        assert_eq!(
            interp_err.exit_code(),
            Some(expected_code),
            "interpreter exit code mismatch for `{source}`: {interp_err}"
        );

        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for (backend, module) in [("vm", &compiled), ("reloaded vm", &loaded)] {
            let vm_err = module
                .execute_value_with_host(&host)
                .expect_err("exit/abort must terminate VM cleanly");
            assert_eq!(
                vm_err.exit_code(),
                Some(expected_code),
                "{backend} exit code mismatch for `{source}`: {vm_err}"
            );
        }
    }
}

#[test]
fn std_permissions_enforce_allowlist_and_denylist_across_interpreter_and_vm() {
    let process_cases = [
        ("std::process::id()", "std::process"),
        ("std::process::exit(0)", "std::process"),
        ("std::process::abort()", "std::process"),
        ("std::process::Command::new(\"echo\")", "std::process"),
        (
            "std::process::Command::new(\"echo\").get_program()",
            "std::process",
        ),
    ];

    // 1. Default BytecodeHost::standard() denies std::process (both free fns and Command methods).
    for (source, cap) in process_cases {
        let compiled = compile(source).unwrap();
        let error = compiled
            .execute_value()
            .expect_err(&format!("default BytecodeHost must deny `{source}`"))
            .to_string();
        assert!(
            error.contains(&format!("capability `{cap}`")) && error.contains("not authorized"),
            "unexpected default host error for `{source}`: {error}"
        );
    }

    // 2. Denylist blocks std::process & std::fs while keeping std::env & std::io allowed.
    let deny_policy = StdPermissions::deny(["process", "fs"]).unwrap();
    let mut engine = rils_runtime::Engine::new();
    engine.set_std_permissions(deny_policy.clone());
    let host = BytecodeHost::with_std_permissions(&deny_policy).unwrap();

    for (source, cap) in [
        ("std::process::id()", "std::process"),
        (
            "std::process::Command::new(\"echo\").get_program()",
            "std::process",
        ),
        ("std::fs::try_exists(\".\")", "std::fs"),
    ] {
        let interp_err = engine
            .eval_value(source)
            .expect_err(&format!("interpreter denylist must reject `{source}`"))
            .to_string();
        assert!(
            interp_err.contains(&format!("capability `{cap}`"))
                && interp_err.contains("not authorized"),
            "interpreter denylist error for `{source}`: {interp_err}"
        );

        let compiled = compile(source).unwrap();
        let vm_err = compiled
            .execute_value_with_host(&host)
            .expect_err(&format!("VM denylist must reject `{source}`"))
            .to_string();
        assert!(
            vm_err.contains(&format!("capability `{cap}`")) && vm_err.contains("not authorized"),
            "VM denylist error for `{source}`: {vm_err}"
        );
    }

    // Allowed capability (`std::env`) still succeeds under that denylist.
    assert!(
        engine
            .eval_value("std::env::temp_dir().len() > 0usize")
            .unwrap()
            .get_cloned::<bool>()
            == Ok(true)
    );
    assert!(
        compile("std::env::temp_dir().len() > 0usize")
            .unwrap()
            .execute_value_with_host(&host)
            .unwrap()
            .get_cloned::<bool>()
            == Ok(true)
    );

    // 3. Whitelist allowing only `std::process` denies `std::io` (`println!`) and `std::env`.
    let allow_only_process = StdPermissions::allow(["std::process"]).unwrap();
    engine.set_std_permissions(allow_only_process.clone());
    let host_only_process = BytecodeHost::with_std_permissions(&allow_only_process).unwrap();

    assert!(
        engine
            .eval_value("std::process::id() > 0u32")
            .unwrap()
            .get_cloned::<bool>()
            == Ok(true)
    );
    assert!(
        compile("std::process::id() > 0u32")
            .unwrap()
            .execute_value_with_host(&host_only_process)
            .unwrap()
            .get_cloned::<bool>()
            == Ok(true)
    );

    for (source, cap) in [
        ("println!(\"blocked\")", "std::io"),
        ("std::env::temp_dir()", "std::env"),
    ] {
        let interp_err = engine
            .eval_value(source)
            .expect_err(&format!("interpreter allowlist must reject `{source}`"))
            .to_string();
        assert!(
            interp_err.contains(&format!("capability `{cap}`"))
                && interp_err.contains("not authorized"),
            "interpreter allowlist error for `{source}`: {interp_err}"
        );

        let vm_err = compile(source)
            .unwrap()
            .execute_value_with_host(&host_only_process)
            .expect_err(&format!("VM allowlist must reject `{source}`"))
            .to_string();
        assert!(
            vm_err.contains(&format!("capability `{cap}`")) && vm_err.contains("not authorized"),
            "VM allowlist error for `{source}`: {vm_err}"
        );
    }
}
