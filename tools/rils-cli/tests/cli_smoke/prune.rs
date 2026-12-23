use std::{fs, process::Command};

use super::temporary_directory;

#[test]
fn cli_compile_prune_and_library_prune_produce_smaller_verified_artifacts() {
    let dir = temporary_directory();
    let src_dir = dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        dir.join("rils.toml"),
        "[project]\nname = \"cli_prune\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(
        src_dir.join("dead.rils"),
        "pub struct Unused { pub v: i32 }\npub fn dead_work() -> i32 { Unused { v: 99 }.v }\n",
    )
    .unwrap();
    fs::write(
        src_dir.join("main.rils"),
        r#"mod dead;
use crate::dead::dead_work;
pub fn kept_api(x: i32) -> i32 { x + 1 }
pub fn unused_api() -> i32 { dead_work() }
kept_api(41)
"#,
    )
    .unwrap();

    let entry = src_dir.join("main.rils");
    let full_out = dir.join("full.rilsbc");
    let pruned_out = dir.join("pruned.rilsbc");
    let stripped_pruned_out = dir.join("pruned-stripped.rilsbc");
    let cache_dir = dir.join(".cache");
    let cli = env!("CARGO_BIN_EXE_rils");

    let run_full = Command::new(cli)
        .args([
            "compile",
            entry.to_str().unwrap(),
            "-o",
            full_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_full.status.success(),
        "{}",
        String::from_utf8_lossy(&run_full.stderr)
    );

    let run_pruned = Command::new(cli)
        .args([
            "compile",
            entry.to_str().unwrap(),
            "-o",
            pruned_out.to_str().unwrap(),
            "--prune",
            "--keep-export",
            "kept_api",
            "--cache-dir",
            cache_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_pruned.status.success(),
        "{}",
        String::from_utf8_lossy(&run_pruned.stderr)
    );

    let run_stripped = Command::new(cli)
        .args([
            "compile",
            entry.to_str().unwrap(),
            "-o",
            stripped_pruned_out.to_str().unwrap(),
            "--prune",
            "--strip",
        ])
        .output()
        .unwrap();
    assert!(
        run_stripped.status.success(),
        "{}",
        String::from_utf8_lossy(&run_stripped.stderr)
    );

    let full_size = fs::metadata(&full_out).unwrap().len();
    let pruned_size = fs::metadata(&pruned_out).unwrap().len();
    let stripped_size = fs::metadata(&stripped_pruned_out).unwrap().len();
    assert!(
        pruned_size < full_size,
        "expected pruned ({pruned_size}) < full ({full_size})"
    );
    assert!(
        stripped_size < pruned_size,
        "expected stripped+pruned ({stripped_size}) < pruned ({pruned_size})"
    );

    for artifact in [&pruned_out, &stripped_pruned_out] {
        let verify = Command::new(cli)
            .args(["verify", artifact.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            verify.status.success(),
            "{}",
            String::from_utf8_lossy(&verify.stderr)
        );
        let run = Command::new(cli)
            .args(["run", "--print-result", artifact.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");
    }

    // Invalid `--keep-export` must fail with non-zero exit code.
    let bad = Command::new(cli)
        .args([
            "compile",
            entry.to_str().unwrap(),
            "--prune",
            "--keep-export",
            "missing_fn",
        ])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("missing_fn"));

    // Library compile with `--prune` removes private dead functions while keeping exports.
    let lib_dir = dir.join("lib_pkg");
    fs::create_dir_all(lib_dir.join("src")).unwrap();
    fs::write(
        lib_dir.join("rils.toml"),
        "[project]\nname = \"lib_prune\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(
        lib_dir.join("src/lib.rils"),
        "fn dead_helper() -> i32 { 999 }\npub fn answer() -> i32 { 42 }\n",
    )
    .unwrap();
    let lib_full = dir.join("lib_full.rilslib");
    let lib_pruned = dir.join("lib_pruned.rilslib");
    assert!(
        Command::new(cli)
            .args([
                "library",
                "compile",
                lib_dir.to_str().unwrap(),
                "-o",
                lib_full.to_str().unwrap(),
            ])
            .output()
            .unwrap()
            .status
            .success()
    );
    let lib_prune_cmd = Command::new(cli)
        .args([
            "library",
            "compile",
            lib_dir.to_str().unwrap(),
            "-o",
            lib_pruned.to_str().unwrap(),
            "--prune",
        ])
        .output()
        .unwrap();
    assert!(
        lib_prune_cmd.status.success(),
        "{}",
        String::from_utf8_lossy(&lib_prune_cmd.stderr)
    );
    assert!(fs::metadata(&lib_pruned).unwrap().len() < fs::metadata(&lib_full).unwrap().len());
    assert!(
        Command::new(cli)
            .args(["library", "verify", lib_pruned.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success()
    );

    fs::remove_dir_all(&dir).unwrap();
}
