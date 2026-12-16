use std::{fs, process::Command};

use super::temporary_directory;

#[test]
fn cli_compile_cache_dir_skips_unchanged_rewrite_and_recompiles_on_edit() {
    let dir = temporary_directory();
    let src_dir = dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        dir.join("rils.toml"),
        "[project]\nname = \"cli_inc\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(src_dir.join("helper.rils"), "pub fn val() -> i32 { 20 }\n").unwrap();
    fs::write(
        src_dir.join("main.rils"),
        "mod helper;\nuse crate::helper::val;\nfn main() -> i32 { val() + 22 }\n",
    )
    .unwrap();

    let entry = src_dir.join("main.rils");
    let out = dir.join("out.rilsbc");
    let cache = dir.join(".cache");
    let cli = env!("CARGO_BIN_EXE_rils");

    let run1 = Command::new(cli)
        .args([
            "compile",
            entry.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
            "--cache-dir",
            cache.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run1.status.success(),
        "{}",
        String::from_utf8_lossy(&run1.stderr)
    );
    assert!(String::from_utf8_lossy(&run1.stdout).contains("wrote "));
    let mtime1 = fs::metadata(&out).unwrap().modified().unwrap();

    // Second run: cache hit + up-to-date output (mtime preserved!).
    let run2 = Command::new(cli)
        .args([
            "compile",
            entry.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
            "--cache-dir",
            cache.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run2.status.success());
    assert!(String::from_utf8_lossy(&run2.stdout).contains("up-to-date "));
    let mtime2 = fs::metadata(&out).unwrap().modified().unwrap();
    assert_eq!(mtime1, mtime2);

    // Edit helper.rils -> recompiles & updates output.
    fs::write(src_dir.join("helper.rils"), "pub fn val() -> i32 { 100 }\n").unwrap();
    let run3 = Command::new(cli)
        .args([
            "compile",
            entry.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
            "--cache-dir",
            cache.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run3.status.success());
    assert!(String::from_utf8_lossy(&run3.stdout).contains("wrote "));

    let exec = Command::new(cli)
        .args(["run", "--print-result", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(exec.status.success());
    assert_eq!(String::from_utf8_lossy(&exec.stdout).trim(), "122");

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cli_library_compile_supports_cache_dir() {
    let dir = temporary_directory();
    let src_dir = dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        dir.join("rils.toml"),
        "[project]\nname = \"cli_inc_lib\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(src_dir.join("lib.rils"), "pub mod lib_mod;\n").unwrap();
    fs::write(src_dir.join("lib_mod.rils"), "pub fn k() -> i32 { 7 }\n").unwrap();

    let out = dir.join("cli_inc_lib.rilslib");
    let cache = dir.join(".cache");
    let cli = env!("CARGO_BIN_EXE_rils");

    let run1 = Command::new(cli)
        .args([
            "library",
            "compile",
            dir.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
            "--cache-dir",
            cache.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run1.status.success(),
        "{}",
        String::from_utf8_lossy(&run1.stderr)
    );
    assert!(String::from_utf8_lossy(&run1.stdout).contains("wrote "));

    let run2 = Command::new(cli)
        .args([
            "library",
            "compile",
            dir.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
            "--cache-dir",
            cache.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(run2.status.success());
    assert!(String::from_utf8_lossy(&run2.stdout).contains("up-to-date "));

    fs::remove_dir_all(&dir).unwrap();
}
