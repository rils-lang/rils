use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

use super::temporary_directory;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/cli_limits")
        .join(name)
}

#[test]
fn step_budget_applies_to_source_bytecode_and_project_entry_points() {
    let directory = temporary_directory();
    let source = directory.join("loop.rils");
    fs::copy(fixture("loop.rils"), &source).unwrap();
    let bytecode = directory.join("loop.rilsbc");
    rils::compile_file(&source)
        .unwrap()
        .write_file(&bytecode)
        .unwrap();
    let project = directory.join("project");
    fs::create_dir_all(project.join("src")).unwrap();
    fs::copy(fixture("project/rils.toml"), project.join("rils.toml")).unwrap();
    fs::copy(
        fixture("project/src/main.rils"),
        project.join("src/main.rils"),
    )
    .unwrap();

    for (path, run_command) in [
        (&source, false),
        (&source, true),
        (&bytecode, false),
        (&bytecode, true),
        (&project, true),
    ] {
        for budget in [None, Some("10"), Some("10000")] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_rils"));
            if run_command {
                command.arg("run");
            }
            command.arg(path).arg("--print-result");
            if let Some(budget) = budget {
                command.args(["--max-steps", budget]);
            }
            let output = command.output().unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            if budget == Some("10") {
                assert!(!output.status.success(), "budget ignored by {command:?}");
                assert!(output.stdout.is_empty(), "{command:?}");
                assert!(
                    stderr.contains("execution exceeded the 10 step limit"),
                    "{stderr}"
                );
            } else {
                assert!(output.status.success(), "{command:?}: {stderr}");
                assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "100");
            }
        }
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn repl_uses_the_budget_and_resets_it_for_each_input() {
    let source = fs::read(fixture("loop.rils")).unwrap();
    for budget in [None, Some("10"), Some("10000")] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rils"));
        command.arg("repl");
        if let Some(budget) = budget {
            command.args(["--max-steps", budget]);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(&source).unwrap();
        input.write_all(b"\n42\nexit\n").unwrap();
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("> 42"),
            "REPL did not recover: {stdout}; {stderr}"
        );
        if budget == Some("10") {
            assert!(
                stderr.contains("execution exceeded the 10 step limit"),
                "{stderr}"
            );
            assert!(!stdout.contains("> 100"));
        } else {
            assert!(stderr.is_empty(), "{stderr}");
            assert!(stdout.contains("> 100"));
        }
    }
}

#[test]
fn cli_can_run_beyond_the_embedded_api_default_step_budget() {
    let directory = temporary_directory();
    let source = directory.join("long_loop.rils");
    fs::copy(fixture("long_loop.rils"), &source).unwrap();
    let module = rils::compile_file(&source).unwrap();
    let error = module
        .execute()
        .expect_err("fixture must exceed the SDK default budget");
    assert!(error.message.contains("1000000 step limit"), "{error}");
    let bytecode = directory.join("long_loop.rilsbc");
    module.write_file(&bytecode).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rils"))
        .arg("--print-result")
        .arg(&bytecode)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "500000");
    fs::remove_dir_all(directory).unwrap();
}
