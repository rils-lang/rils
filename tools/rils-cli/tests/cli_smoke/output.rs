use std::{fs, path::Path, process::Command};

use super::temporary_directory;

#[test]
fn source_full_and_stripped_bytecode_agree_on_stdout_and_return_values() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let base64_stdout = concat!(
        "data:application/octet-stream;base64,+/8A+g==\n",
        "/attachments/-_8A-g\n",
        "device payload: .~y0.W==\n",
    );
    let directory = temporary_directory();
    let full = directory.join("full.rilsbc");
    let stripped = directory.join("stripped.rilsbc");
    for (source, printed, result) in [
        (
            "../../examples/base64/src/main.rils",
            base64_stdout,
            "-_8A-g\n",
        ),
        ("tests/fixtures/cli_limits/loop.rils", "", "100\n"),
        (
            "tests/fixtures/cli_output/print_unit.rils",
            "first line\nlast",
            "",
        ),
    ] {
        let entry = root.join(source);
        let module = rils::compile_file(&entry).unwrap();
        module.write_file(&full).unwrap();
        module.write_stripped_file(&stripped).unwrap();
        let with_result = format!("{printed}{result}");
        for input in [&entry, &full, &stripped] {
            for (flag, expected) in [(false, printed), (true, with_result.as_str())] {
                let mut command = Command::new(env!("CARGO_BIN_EXE_rils"));
                command.arg("run").arg(input);
                if flag {
                    command.arg("--print-result");
                }
                let output = command.output().unwrap();
                assert!(
                    output.status.success(),
                    "{source}, {command:?}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(output.stderr.is_empty(), "{source}, {command:?}");
                assert_eq!(
                    std::str::from_utf8(&output.stdout).unwrap(),
                    expected,
                    "{source}, {command:?}"
                );
            }
        }
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn bytecode_run_is_default_open_and_respects_std_permission_flags() {
    let directory = temporary_directory();
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/standard_fs.rils");
    let image = directory.join("fs.rilsbc");
    rils::compile_file(&entry)
        .unwrap()
        .write_file(&image)
        .unwrap();

    // Default-open: compiled bytecode can use std::fs just like source scripts.
    let ok_output = Command::new(env!("CARGO_BIN_EXE_rils"))
        .current_dir(&directory)
        .arg("run")
        .arg(&image)
        .output()
        .unwrap();
    assert!(
        ok_output.status.success(),
        "default-open bytecode run failed: {}",
        String::from_utf8_lossy(&ok_output.stderr)
    );

    // Explicit --deny-std fs blocks std::fs consistently across source and bytecode.
    for target in [&entry, &image] {
        let output = Command::new(env!("CARGO_BIN_EXE_rils"))
            .current_dir(&directory)
            .args(["run", "--deny-std", "fs"])
            .arg(target)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{target:?} should be denied");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("capability `std::fs`") && error.contains("not authorized"),
            "{target:?}: {error}"
        );
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn run_forwards_cli_arguments_to_std_env_args_and_sandboxes_bytecode_env() {
    let directory = temporary_directory();
    let script = directory.join("echo_args.rils");
    fs::write(
        &script,
        r#"
fn main() {
    let args = std::env::args();
    println!("{}", args.len());
    for arg in args {
        println!("{}", arg);
    }
}
"#,
    )
    .unwrap();

    // 1. Source script receives [script_path, forwarded_args...] via `rils run <script> -- <args...>`.
    let script_output = Command::new(env!("CARGO_BIN_EXE_rils"))
        .args([
            "run",
            script.to_str().unwrap(),
            "--",
            "alpha",
            "--flag",
            "42",
        ])
        .output()
        .unwrap();
    assert!(
        script_output.status.success(),
        "script run failed: {}",
        String::from_utf8_lossy(&script_output.stderr)
    );
    let lines: Vec<&str> = std::str::from_utf8(&script_output.stdout)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(lines.len(), 5, "unexpected stdout: {lines:?}");
    assert_eq!(lines[0], "4");
    assert!(
        lines[1].ends_with("echo_args.rils"),
        "expected argv[0] to end with echo_args.rils, got `{}`",
        lines[1]
    );
    assert_eq!(&lines[2..], &["alpha", "--flag", "42"]);

    // 2. Project directory run forwards trailing args as well.
    let project_dir = directory.join("app");
    fs::create_dir_all(project_dir.join("src")).unwrap();
    fs::write(
        project_dir.join("rils.toml"),
        "[project]\nname = \"env_cli_app\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(
        project_dir.join("src/main.rils"),
        r#"
fn main() {
    let args = std::env::args();
    for arg in args {
        println!("{}", arg);
    }
}
"#,
    )
    .unwrap();
    let project_output = Command::new(env!("CARGO_BIN_EXE_rils"))
        .args(["run", project_dir.to_str().unwrap(), "--", "hello", "world"])
        .output()
        .unwrap();
    assert!(
        project_output.status.success(),
        "project run failed: {}",
        String::from_utf8_lossy(&project_output.stderr)
    );
    let project_lines: Vec<&str> = std::str::from_utf8(&project_output.stdout)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(
        project_lines.len(),
        3,
        "unexpected stdout: {project_lines:?}"
    );
    assert!(
        project_lines[0].ends_with("main.rils"),
        "expected argv[0] to end with main.rils, got `{}`",
        project_lines[0]
    );
    assert_eq!(&project_lines[1..], &["hello", "world"]);

    // 3. Running a precompiled .rilsbc image also grants `std::env` by default, and
    // `--deny-std env` denies it cleanly.
    let image = directory.join("echo_args.rilsbc");
    rils::compile_file(&script)
        .unwrap()
        .write_file(&image)
        .unwrap();
    let bytecode_ok = Command::new(env!("CARGO_BIN_EXE_rils"))
        .args(["run", image.to_str().unwrap(), "--", "alpha"])
        .output()
        .unwrap();
    assert!(
        bytecode_ok.status.success(),
        "default-open bytecode std::env failed: {}",
        String::from_utf8_lossy(&bytecode_ok.stderr)
    );
    let bytecode_lines: Vec<&str> = std::str::from_utf8(&bytecode_ok.stdout)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(bytecode_lines.len(), 3);
    assert_eq!(bytecode_lines[0], "2");
    assert_eq!(bytecode_lines[2], "alpha");

    let bytecode_denied = Command::new(env!("CARGO_BIN_EXE_rils"))
        .args([
            "run",
            "--deny-std",
            "env",
            image.to_str().unwrap(),
            "--",
            "alpha",
        ])
        .output()
        .unwrap();
    assert!(!bytecode_denied.status.success());
    let stderr = String::from_utf8_lossy(&bytecode_denied.stderr);
    assert!(
        stderr.contains("capability `std::env`") && stderr.contains("not authorized"),
        "expected std::env sandbox error, got: {stderr}"
    );

    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn run_reports_result_err_to_stderr_with_nonzero_exit_across_backends() {
    let directory = temporary_directory();

    let single_file_cases: &[(&str, &str, &str, &str)] = &[
        (
            "propagated_string_err",
            r#"
fn parse_cfg() -> Result<i32, string> {
    Err("Invalid argument count".to_string())
}
fn main() -> Result<(), string> {
    let _ = parse_cfg()?;
    Ok(())
}
"#,
            "",
            "Error: \"Invalid argument count\"\n",
        ),
        (
            "stdout_before_err",
            r#"
fn main() -> Result<(), string> {
    println!("before error");
    Err("boom".to_string())
}
"#,
            "before error\n",
            "Error: \"boom\"\n",
        ),
        (
            "var_error",
            r#"
fn main() -> Result<(), std::env::VarError> {
    Err(std::env::VarError::NotPresent)
}
"#,
            "",
            "Error: NotPresent\n",
        ),
        (
            "plain_struct_without_debug_impl",
            r#"
struct PlainError { code: i32 }
fn main() -> Result<(), PlainError> {
    Err(PlainError { code: 7 })
}
"#,
            "",
            "Error: PlainError { code: 7 }\n",
        ),
    ];

    for (name, source, expected_stdout, expected_stderr) in single_file_cases {
        let script = directory.join(format!("{name}.rils"));
        let full = directory.join(format!("{name}.rilsbc"));
        let stripped = directory.join(format!("{name}_stripped.rilsbc"));
        fs::write(&script, source).unwrap();
        let module = rils::compile_file(&script).unwrap();
        module.write_file(&full).unwrap();
        module.write_stripped_file(&stripped).unwrap();

        let print_flags: &[bool] = if *name == "propagated_string_err" {
            &[false, true]
        } else {
            &[false]
        };
        for input in [&script, &full, &stripped] {
            for &print_result in print_flags {
                let mut command = Command::new(env!("CARGO_BIN_EXE_rils"));
                command.arg("run").arg(input);
                if print_result {
                    command.arg("--print-result");
                }
                let output = command.output().unwrap();
                assert!(
                    !output.status.success(),
                    "{name} ({input:?}, print_result={print_result}) must fail on Result::Err"
                );
                assert_eq!(
                    std::str::from_utf8(&output.stdout).unwrap(),
                    *expected_stdout,
                    "{name} ({input:?}, print_result={print_result}) stdout"
                );
                assert_eq!(
                    std::str::from_utf8(&output.stderr).unwrap(),
                    *expected_stderr,
                    "{name} ({input:?}, print_result={print_result}) stderr"
                );
            }
        }
    }

    // Multi-file project with custom `impl core::fmt::Debug` across modules.
    let project_dir = directory.join("custom_debug_err_app");
    fs::create_dir_all(project_dir.join("src")).unwrap();
    fs::write(
        project_dir.join("rils.toml"),
        "[project]\nname = \"custom_debug_err_app\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(
        project_dir.join("src/errors.rils"),
        r#"
pub struct AppError {
    pub code: i32,
    pub message: string,
}

impl core::fmt::Debug for AppError {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> Result<(), core::fmt::FormatError> {
        f.write_str(&format!("AppError#{}: {}", self.code, self.message))
    }
}
"#,
    )
    .unwrap();
    fs::write(
        project_dir.join("src/main.rils"),
        r#"
mod errors;
use crate::errors::AppError;

fn run_task() -> Result<(), AppError> {
    Err(AppError {
        code: 42,
        message: "bad input".to_string(),
    })
}

fn main() -> Result<(), AppError> {
    run_task()?;
    Ok(())
}
"#,
    )
    .unwrap();
    let project_full = directory.join("custom_debug_err_app.rilsbc");
    let project_stripped = directory.join("custom_debug_err_app_stripped.rilsbc");
    let project_module = rils::compile_file(project_dir.join("src/main.rils")).unwrap();
    project_module.write_file(&project_full).unwrap();
    project_module
        .write_stripped_file(&project_stripped)
        .unwrap();

    for input in [&project_dir, &project_full, &project_stripped] {
        let output = Command::new(env!("CARGO_BIN_EXE_rils"))
            .args(["run", input.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{input:?} must fail");
        assert!(output.stdout.is_empty(), "{input:?} stdout must be empty");
        assert_eq!(
            std::str::from_utf8(&output.stderr).unwrap(),
            "Error: AppError#42: bad input\n",
            "{input:?} must invoke custom Debug::fmt"
        );
    }

    // Ok(...) exits 0 silently by default, and prints Ok(...) with --print-result.
    // A user-defined enum with an `Err` variant is NOT mistaken for `core::result::Result::Err`.
    let success_cases: &[(&str, &str, &str)] = &[
        (
            "ok_unit",
            "fn main() -> Result<(), string> { Ok(()) }\n",
            "Ok(())\n",
        ),
        (
            "ok_int",
            "fn main() -> Result<i32, string> { Ok(42) }\n",
            "Ok(42)\n",
        ),
        (
            "user_enum_named_err",
            "enum Outcome { Ok(i32), Err(string) }\nfn main() -> Outcome { Outcome::Err(\"custom\".to_string()) }\n",
            "Outcome::Err(custom)\n",
        ),
    ];
    for (name, source, printed) in success_cases {
        let script = directory.join(format!("{name}.rils"));
        let full = directory.join(format!("{name}.rilsbc"));
        fs::write(&script, source).unwrap();
        rils::compile_file(&script)
            .unwrap()
            .write_file(&full)
            .unwrap();
        for input in [&script, &full] {
            for (flag, expected_stdout) in [(false, ""), (true, *printed)] {
                let mut command = Command::new(env!("CARGO_BIN_EXE_rils"));
                command.arg("run").arg(input);
                if flag {
                    command.arg("--print-result");
                }
                let output = command.output().unwrap();
                assert!(
                    output.status.success(),
                    "{name} ({input:?}, flag={flag}) should succeed: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(output.stderr.is_empty(), "{name} ({input:?}, flag={flag})");
                assert_eq!(
                    std::str::from_utf8(&output.stdout).unwrap(),
                    expected_stdout,
                    "{name} ({input:?}, flag={flag})"
                );
            }
        }
    }

    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn run_respects_toml_permissions_cli_overrides_and_process_exit_codes() {
    let directory = temporary_directory();
    let project_dir = directory.join("perm_app");
    fs::create_dir_all(project_dir.join("src")).unwrap();
    fs::write(
        project_dir.join("rils.toml"),
        "[project]\nname = \"perm_app\"\nsrc = \"src\"\n\n[permissions]\ndeny = [\"process\"]\n",
    )
    .unwrap();
    fs::write(
        project_dir.join("src/main.rils"),
        r#"
fn main() {
    let pid = std::process::id();
    println!("{}", pid);
}
"#,
    )
    .unwrap();
    let bytecode_in_project = project_dir.join("perm_app.rilsbc");
    rils::compile_file(project_dir.join("src/main.rils"))
        .unwrap()
        .write_file(&bytecode_in_project)
        .unwrap();

    // 1. rils.toml `[permissions] deny = ["process"]` blocks both project source and bytecode inside project.
    for target in [&project_dir, &bytecode_in_project] {
        let output = Command::new(env!("CARGO_BIN_EXE_rils"))
            .args(["run", target.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            !output.status.success(),
            "{target:?} must be blocked by rils.toml"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("capability `std::process`") && stderr.contains("not authorized"),
            "{target:?}: {stderr}"
        );
    }

    // 2. CLI `--allow-std io,process` overrides rils.toml `[permissions]`.
    for target in [&project_dir, &bytecode_in_project] {
        let output = Command::new(env!("CARGO_BIN_EXE_rils"))
            .args(["run", "--allow-std", "io,process", target.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{target:?} CLI override should allow std::process: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = std::str::from_utf8(&output.stdout).unwrap().trim();
        assert!(
            stdout.parse::<u32>().is_ok_and(|pid| pid > 0),
            "stdout: {stdout}"
        );
    }

    // 3. CLI `--allow-std none` blocks even `println!` (`std::io`).
    let io_script = directory.join("hello.rils");
    fs::write(&io_script, "fn main() { println!(\"hi\"); }\n").unwrap();
    let denied_io = Command::new(env!("CARGO_BIN_EXE_rils"))
        .args(["run", "--allow-std", "none", io_script.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!denied_io.status.success());
    let stderr = String::from_utf8_lossy(&denied_io.stderr);
    assert!(
        stderr.contains("capability `std::io`") && stderr.contains("not authorized"),
        "{stderr}"
    );

    // 4. `std::process::exit(code)` and `std::process::abort()` propagate clean exit codes
    // without printing runtime/bytecode error diagnostics across both source and bytecode.
    for (name, body, expected_code) in [
        (
            "exit_zero",
            "fn main() { println!(\"ok\"); std::process::exit(0); println!(\"unreachable\"); }\n",
            0,
        ),
        ("exit_seven", "fn main() { std::process::exit(7); }\n", 7),
        ("abort_proc", "fn main() { std::process::abort(); }\n", 134),
    ] {
        let script = directory.join(format!("{name}.rils"));
        let image = directory.join(format!("{name}.rilsbc"));
        fs::write(&script, body).unwrap();
        rils::compile_file(&script)
            .unwrap()
            .write_file(&image)
            .unwrap();

        for target in [&script, &image] {
            let output = Command::new(env!("CARGO_BIN_EXE_rils"))
                .args(["run", target.to_str().unwrap()])
                .output()
                .unwrap();
            assert_eq!(
                output.status.code(),
                Some(expected_code),
                "{name} ({target:?}) stderr: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                output.stderr.is_empty(),
                "{name} ({target:?}) expected empty stderr, got: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            if expected_code == 0 {
                assert_eq!(std::str::from_utf8(&output.stdout).unwrap(), "ok\n");
            }
        }
    }

    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn run_supports_std_time_and_enforces_time_permission() {
    let directory = temporary_directory();
    let script = directory.join("timer.rils");
    let image = directory.join("timer.rilsbc");
    fs::write(
        &script,
        r#"
use std::time::{Duration, Instant, sleep};

fn main() {
    let start = Instant::now();
    sleep(Duration::from_millis(2u64));
    let elapsed = start.elapsed();
    println!("{}", elapsed.as_nanos() > 0u128);
}
"#,
    )
    .unwrap();
    rils::compile_file(&script)
        .unwrap()
        .write_file(&image)
        .unwrap();

    // Default-open allows std::time across source and bytecode.
    for target in [&script, &image] {
        let output = Command::new(env!("CARGO_BIN_EXE_rils"))
            .args(["run", target.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{target:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(std::str::from_utf8(&output.stdout).unwrap().trim(), "true");
    }

    // `--deny-std time` blocks std::time across both source and bytecode.
    for target in [&script, &image] {
        let output = Command::new(env!("CARGO_BIN_EXE_rils"))
            .args(["run", "--deny-std", "time", target.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{target:?} should be denied");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("capability `std::time`") && stderr.contains("not authorized"),
            "{target:?}: {stderr}"
        );
    }

    fs::remove_dir_all(directory).unwrap();
}
