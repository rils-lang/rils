use clap::Parser;

use super::{Cli, CliCommand, HostManifestCommand};

#[test]
fn cli_uses_a_platform_maximum_step_budget_without_changing_host_defaults() {
    for args in [
        vec!["rils"],
        vec!["rils", "repl"],
        vec!["rils", "run", "app.rilsbc"],
    ] {
        let cli = Cli::try_parse_from(args).unwrap();
        let limits = cli.execution_limits();
        assert_eq!(limits.max_steps, usize::MAX);
        assert_eq!(
            limits.max_call_depth,
            rils::ExecutionLimits::default().max_call_depth
        );
    }
    assert_eq!(rils::ExecutionLimits::default().max_steps, 1_000_000);
}

#[test]
fn execution_step_budget_is_global_and_positive() {
    for args in [
        vec!["rils", "--max-steps", "123", "app.rils"],
        vec!["rils", "app.rils", "--max-steps", "123"],
        vec!["rils", "--max-steps", "123", "run", "app.rilsbc"],
        vec!["rils", "run", "app.rilsbc", "--max-steps", "123"],
        vec!["rils", "repl", "--max-steps", "123"],
    ] {
        let cli = Cli::try_parse_from(args).unwrap();
        assert_eq!(cli.execution_limits().max_steps, 123);
    }
    let maximum = usize::MAX.to_string();
    let cli = Cli::try_parse_from(["rils", "--max-steps", &maximum, "repl"]).unwrap();
    assert_eq!(cli.execution_limits().max_steps, usize::MAX);
    let overflow = (usize::MAX as u128 + 1).to_string();
    for invalid in ["0", "-1", "abc", overflow.as_str()] {
        assert!(Cli::try_parse_from(["rils", "--max-steps", invalid, "repl"]).is_err());
    }
}

#[test]
fn print_result_applies_to_direct_and_explicit_run_commands() {
    for args in [
        vec!["rils", "--print-result"],
        vec!["rils", "--print-result", "run"],
        vec!["rils", "run", "--print-result"],
        vec!["rils", "app.rils", "--print-result"],
        vec!["rils", "--print-result", "run", "app.rilsbc"],
    ] {
        let command = Cli::try_parse_from(args).unwrap().into_command().unwrap();
        assert!(matches!(command, CliCommand::Run(run) if run.print_result));
    }
    for args in [
        vec!["rils", "--print-result", "compile", "app.rils"],
        vec!["rils", "verify", "app.rilsbc", "--print-result"],
    ] {
        assert!(
            Cli::try_parse_from(args)
                .and_then(Cli::into_command)
                .is_err()
        );
    }
}

#[test]
fn parses_nested_host_manifest_link_command() {
    let cli = Cli::try_parse_from([
        "rils",
        "host-manifest",
        "link",
        "project",
        "--output",
        "host.rilshm",
    ])
    .expect("parse host-manifest link");

    assert!(matches!(
        cli.command,
        Some(CliCommand::HostManifest {
            command: HostManifestCommand::Link { input, output }
        }) if input == "project" && output == "host.rilshm"
    ));
}

#[test]
fn parses_compile_and_library_cache_dir_flags() {
    let compile_cli = Cli::try_parse_from([
        "rils",
        "compile",
        "src/main.rils",
        "--strip",
        "--cache-dir",
        ".rils/cache",
        "-o",
        "out.rilsbc",
    ])
    .expect("parse compile --cache-dir");
    assert!(matches!(
        compile_cli.command,
        Some(CliCommand::Compile {
            strip: true,
            cache_dir: Some(dir),
            output,
        }) if dir == std::path::Path::new(".rils/cache")
            && output.input == "src/main.rils"
            && output.output.as_deref() == Some("out.rilsbc")
    ));

    let lib_cli = Cli::try_parse_from([
        "rils",
        "library",
        "compile",
        ".",
        "--cache-dir",
        "Library/RilsCache",
    ])
    .expect("parse library compile --cache-dir");
    assert!(matches!(
        lib_cli.command,
        Some(CliCommand::Library {
            command: super::LibraryCommand::Compile {
                cache_dir: Some(dir),
                ..
            }
        }) if dir == std::path::Path::new("Library/RilsCache")
    ));
}
