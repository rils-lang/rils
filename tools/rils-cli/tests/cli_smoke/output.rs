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
fn bytecode_terminal_io_does_not_grant_filesystem_access() {
    let directory = temporary_directory();
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/standard_fs.rils");
    let image = directory.join("fs.rilsbc");
    rils::compile_file(entry)
        .unwrap()
        .write_file(&image)
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rils"))
        .current_dir(&directory)
        .arg("run")
        .arg("--print-result")
        .arg(image)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("capability `std::fs`") && error.contains("not authorized"),
        "{error}"
    );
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

    // 3. Running a precompiled .rilsbc image does NOT grant `std::env` capability by default.
    let image = directory.join("echo_args.rilsbc");
    rils::compile_file(&script)
        .unwrap()
        .write_file(&image)
        .unwrap();
    let bytecode_output = Command::new(env!("CARGO_BIN_EXE_rils"))
        .args(["run", image.to_str().unwrap(), "--", "alpha"])
        .output()
        .unwrap();
    assert!(!bytecode_output.status.success());
    let stderr = String::from_utf8_lossy(&bytecode_output.stderr);
    assert!(
        stderr.contains("capability `std::env`") && stderr.contains("not authorized"),
        "expected std::env sandbox error, got: {stderr}"
    );

    fs::remove_dir_all(directory).unwrap();
}
