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
