use std::{
    fs,
    process::{self, Command},
    time::{SystemTime, UNIX_EPOCH},
};

#[path = "cli_smoke/incremental.rs"]
mod incremental;
#[path = "cli_smoke/limits.rs"]
mod limits;
#[path = "cli_smoke/output.rs"]
mod output;
#[path = "cli_smoke/prune.rs"]
mod prune;

fn temporary_directory() -> std::path::PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock precedes the Unix epoch")
        .as_nanos();
    let directory = std::env::temp_dir().join(format!("rils-cli-{}/{}", process::id(), nonce));
    fs::create_dir_all(&directory).expect("create temporary CLI test directory");
    directory
}

#[test]
fn compiles_verifies_and_runs_a_bytecode_module() {
    let directory = temporary_directory();
    let source = directory.join("main.rils");
    let bytecode = directory.join("main.rilsbc");
    fs::write(&source, "40 + 2\n").expect("write CLI test source");

    let cli = env!("CARGO_BIN_EXE_rils");
    let compile = Command::new(cli)
        .args([
            "compile",
            source.to_str().unwrap(),
            "-o",
            bytecode.to_str().unwrap(),
        ])
        .output()
        .expect("run rils compile");
    assert!(
        compile.status.success(),
        "compile failed: {}",
        String::from_utf8_lossy(&compile.stderr)
    );

    let verify = Command::new(cli)
        .args(["verify", bytecode.to_str().unwrap()])
        .output()
        .expect("run rils verify");
    assert!(
        verify.status.success(),
        "verify failed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );

    let run = Command::new(cli)
        .args(["run", bytecode.to_str().unwrap()])
        .output()
        .expect("run rils run");
    assert!(
        run.status.success(),
        "run failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.stdout.is_empty());

    fs::remove_dir_all(&directory).expect("remove temporary CLI test directory");
}

#[test]
fn displays_help_on_request() {
    let cli = env!("CARGO_BIN_EXE_rils");
    let help = Command::new(cli)
        .arg("--help")
        .output()
        .expect("run rils --help");
    assert!(
        help.status.success(),
        "help failed: {}",
        String::from_utf8_lossy(&help.stderr)
    );
    let output = String::from_utf8_lossy(&help.stdout);
    assert!(output.contains("Usage: rils"));
    assert!(output.contains("repl"));
}

#[test]
fn runs_a_project_directory() {
    let directory = temporary_directory();
    let source_directory = directory.join("src");
    fs::create_dir_all(&source_directory).expect("create project source directory");
    fs::write(
        directory.join("rils.toml"),
        "[project]\nname = \"cli_project\"\nsrc = \"src\"\n",
    )
    .expect("write project manifest");
    fs::write(
        source_directory.join("main.rils"),
        "fn main() -> i32 { 42 }\n",
    )
    .expect("write project entry");

    let cli = env!("CARGO_BIN_EXE_rils");
    let run = Command::new(cli)
        .args(["run", directory.to_str().unwrap()])
        .output()
        .expect("run rils project directory");
    assert!(
        run.status.success(),
        "project run failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    fs::remove_dir_all(&directory).expect("remove temporary CLI test directory");
}

#[test]
fn runs_all_bundled_examples() {
    let cli = env!("CARGO_BIN_EXE_rils");
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let examples = repository.join("examples");
    let working_directory = temporary_directory();
    let mut entries = fs::read_dir(&examples)
        .expect("read bundled examples directory")
        .map(|entry| entry.expect("read bundled example entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "rils")
                || path.join("rils.toml").is_file()
        })
        .collect::<Vec<_>>();
    entries.sort();

    assert!(!entries.is_empty(), "no runnable bundled examples found");
    for entry in entries {
        let result = Command::new(cli)
            .args(["run", entry.to_str().expect("example path is UTF-8")])
            .current_dir(&working_directory)
            .output()
            .expect("run bundled example through CLI");
        assert!(
            result.status.success(),
            "example `{}` failed: {}",
            entry.display(),
            String::from_utf8_lossy(&result.stderr)
        );
    }

    fs::remove_dir_all(&working_directory).expect("remove example working directory");
}

#[test]
fn default_and_explicit_files_select_independent_entries() {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_entries");
    let cli = env!("CARGO_BIN_EXE_rils");
    for (args, expected) in [
        (vec!["run"], "default"),
        (vec!["run", "."], "default"),
        (vec!["run", "other.rils"], "other"),
    ] {
        let output = Command::new(cli)
            .args(args)
            .current_dir(&directory)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), expected);
    }
    let output = Command::new(cli)
        .arg("run")
        .current_dir(directory.join("without_main"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("main.rils"));
}

#[test]
fn unknown_subcommand_reports_unrecognized_command_instead_of_bytecode_error() {
    let cli = env!("CARGO_BIN_EXE_rils");
    for unknown in ["new", "nonexistent.rils"] {
        let output = Command::new(cli).arg(unknown).output().unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!("unrecognized subcommand '{unknown}'")),
            "expected unrecognized subcommand error for `{unknown}`, got: {stderr}"
        );
    }
}

#[test]
fn compiles_project_directory_manifest_and_relative_entry_paths() {
    let directory = temporary_directory();
    let source_directory = directory.join("src");
    fs::create_dir_all(&source_directory).expect("create project source directory");
    fs::write(
        directory.join("rils.toml"),
        "[project]\nname = \"cli_compile_project\"\nsrc = \"src\"\n",
    )
    .expect("write project manifest");
    fs::write(
        source_directory.join("main.rils"),
        r#"fn check(flag: bool) -> Result<i32, &str> {
    if flag { Ok(42) } else { Err("failed") }
}

fn main() -> i32 {
    if let Err(err) = check(false) {
        let _ = err;
    }
    if let Ok(value) = check(true) {
        value
    } else {
        0
    }
}
"#,
    )
    .expect("write project entry");

    let cli = env!("CARGO_BIN_EXE_rils");

    // 1. `rils compile .` writes `<project_name>.rilsbc` in the project directory.
    let compile_dot = Command::new(cli)
        .args(["compile", "."])
        .current_dir(&directory)
        .output()
        .expect("run rils compile .");
    assert!(
        compile_dot.status.success(),
        "compile . failed: {}",
        String::from_utf8_lossy(&compile_dot.stderr)
    );
    let default_bytecode = directory.join("cli_compile_project.rilsbc");
    assert!(
        default_bytecode.is_file(),
        "expected {}",
        default_bytecode.display()
    );

    let run_bytecode = Command::new(cli)
        .args(["run", "--print-result", "cli_compile_project.rilsbc"])
        .current_dir(&directory)
        .output()
        .expect("run compiled project bytecode");
    assert!(
        run_bytecode.status.success(),
        "{}",
        String::from_utf8_lossy(&run_bytecode.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run_bytecode.stdout).trim(), "42");

    // 2. Bare `rils compile` defaults to `.`, and `rils compile rils.toml` also resolves the entry.
    for args in [vec!["compile"], vec!["compile", "rils.toml"]] {
        let out = Command::new(cli)
            .args(&args)
            .current_dir(&directory)
            .output()
            .expect("compile project");
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // 3. Relative file paths work for both `rils compile` and `rils run`.
    let compile_rel = Command::new(cli)
        .args(["compile", "src/main.rils"])
        .current_dir(&directory)
        .output()
        .expect("compile relative entry");
    assert!(
        compile_rel.status.success(),
        "compile src/main.rils failed: {}",
        String::from_utf8_lossy(&compile_rel.stderr)
    );
    assert!(source_directory.join("main.rilsbc").is_file());

    let run_rel = Command::new(cli)
        .args(["run", "--print-result", "src/main.rils"])
        .current_dir(&directory)
        .output()
        .expect("run relative entry");
    assert!(
        run_rel.status.success(),
        "run src/main.rils failed: {}",
        String::from_utf8_lossy(&run_rel.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run_rel.stdout).trim(), "42");

    fs::remove_dir_all(&directory).expect("remove temporary CLI test directory");
}

#[test]
fn rils_scripts_benchmark_unit_tests_and_compare_cli_pass() {
    let cli = env!("CARGO_BIN_EXE_rils");
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .join("../..")
        .canonicalize()
        .expect("resolve repository root");

    // 1. Run Rils self-tests exercising benchmark build/sha256/time_fmt/compare/suites.
    let unit = Command::new(cli)
        .args([
            "run",
            "tools/rils-scripts",
            "--",
            "benchmark",
            "--self-test",
        ])
        .current_dir(&repo_root)
        .output()
        .expect("run benchmark --self-test");
    assert!(
        unit.status.success(),
        "benchmark_script_tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&unit.stdout),
        String::from_utf8_lossy(&unit.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&unit.stdout).trim(),
        "benchmark_script_tests ok"
    );

    // 1b. Run Rils self-tests for release-rils publish_order & dev-dependency cycle handling.
    let release_unit = Command::new(cli)
        .args([
            "run",
            "tools/rils-scripts",
            "--",
            "release-rils",
            "--self-test",
        ])
        .current_dir(&repo_root)
        .output()
        .expect("run release-rils --self-test");
    assert!(
        release_unit.status.success(),
        "release-rils --self-test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&release_unit.stdout),
        String::from_utf8_lossy(&release_unit.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&release_unit.stdout).trim(),
        "release_rils_tests ok"
    );

    // 2. Run `rils run tools/rils-scripts -- benchmark --compare` end-to-end with `--json-out`.
    let directory = temporary_directory();
    let base_path = directory.join("base.json");
    let head_path = directory.join("head.json");
    let diff_path = directory.join("diff.json");
    fs::write(
        &base_path,
        r#"{"schema_version":2,"scenario":"vm-empty-call","median_ns":1000000,"median_allocations":10,"median_allocated_bytes":1000,"median_peak_live_bytes":500}"#,
    )
    .expect("write base benchmark json");
    fs::write(
        &head_path,
        r#"{"schema_version":2,"scenario":"vm-empty-call","median_ns":500000,"median_allocations":5,"median_allocated_bytes":500,"median_peak_live_bytes":250}"#,
    )
    .expect("write head benchmark json");

    let compare = Command::new(cli)
        .args([
            "run",
            "tools/rils-scripts",
            "--",
            "benchmark",
            "--compare",
            base_path.to_str().unwrap(),
            head_path.to_str().unwrap(),
            "--json-out",
            diff_path.to_str().unwrap(),
        ])
        .current_dir(&repo_root)
        .output()
        .expect("run rils-scripts benchmark --compare");
    assert!(
        compare.status.success(),
        "benchmark --compare failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compare.stdout),
        String::from_utf8_lossy(&compare.stderr)
    );
    let stdout = String::from_utf8_lossy(&compare.stdout);
    assert!(stdout.contains("`vm-empty-call`"), "{stdout}");
    assert!(stdout.contains("2.00x"), "{stdout}");
    assert!(stdout.contains("improvement"), "{stdout}");
    let diff_json = fs::read_to_string(&diff_path).expect("read diff json");
    assert!(
        diff_json.contains("\"kind\": \"comparison\""),
        "{diff_json}"
    );
    assert!(diff_json.contains("\"matched_count\": 1"), "{diff_json}");

    fs::remove_dir_all(&directory).expect("remove temporary CLI test directory");
}
