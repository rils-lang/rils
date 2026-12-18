use clap::Parser;

use super::{Cli, CliCommand, HostManifestCommand};

#[test]
fn cli_uses_a_platform_maximum_step_budget_without_changing_host_defaults() {
    for args in [
        vec!["rils", "run"],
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
fn cli_requires_an_explicit_subcommand() {
    for args in [
        vec!["rils"],
        vec!["rils", "new"],
        vec!["rils", "app.rils"],
        vec!["rils", "app.rilsbc"],
        vec!["rils", "--print-result"],
        vec!["rils", "--print-result", "app.rils"],
    ] {
        assert!(
            Cli::try_parse_from(&args).is_err(),
            "expected explicit subcommand error for {args:?}"
        );
    }
    let error = Cli::try_parse_from(["rils", "new"])
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("unrecognized subcommand 'new'"),
        "unexpected error: {error}"
    );
}

#[test]
fn execution_step_budget_is_global_and_positive() {
    for args in [
        vec!["rils", "--max-steps", "123", "run", "app.rils"],
        vec!["rils", "run", "app.rils", "--max-steps", "123"],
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
fn print_result_applies_only_to_run_command() {
    for args in [
        vec!["rils", "run", "--print-result"],
        vec!["rils", "run", "app.rils", "--print-result"],
        vec!["rils", "run", "--print-result", "app.rilsbc"],
    ] {
        let cli = Cli::try_parse_from(args).unwrap();
        assert!(matches!(cli.command, CliCommand::Run(run) if run.print_result));
    }
    for args in [
        vec!["rils", "--print-result", "run"],
        vec!["rils", "--print-result", "compile", "app.rils"],
        vec!["rils", "verify", "app.rilsbc", "--print-result"],
    ] {
        assert!(Cli::try_parse_from(args).is_err());
    }
}

#[test]
fn run_defaults_to_bytecode_vm_and_accepts_interpreter_opt_in() {
    let default_run = Cli::try_parse_from(["rils", "run", "app.rils"]).unwrap();
    assert!(matches!(
        default_run.command,
        CliCommand::Run(run) if !run.interpreter
    ));

    let interpreted_run =
        Cli::try_parse_from(["rils", "run", "--interpreter", "app.rils"]).unwrap();
    assert!(matches!(
        interpreted_run.command,
        CliCommand::Run(run) if run.interpreter
    ));
}

#[test]
fn run_forwards_trailing_arguments_after_double_dash() {
    let default_target =
        Cli::try_parse_from(["rils", "run", "--", "alpha", "--beta", "-n", "1"]).unwrap();
    assert!(matches!(
        default_target.command,
        CliCommand::Run(run) if run.path.is_none() && run.args == ["alpha", "--beta", "-n", "1"]
    ));

    let explicit_target = Cli::try_parse_from([
        "rils",
        "run",
        "--print-result",
        "app.rils",
        "--",
        "--flag",
        "value",
    ])
    .unwrap();
    assert!(matches!(
        explicit_target.command,
        CliCommand::Run(run)
            if run.print_result
                && run.path.as_deref() == Some(std::path::Path::new("app.rils"))
                && run.args == ["--flag", "value"]
    ));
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
        CliCommand::HostManifest {
            command: HostManifestCommand::Link { input, output }
        } if input == "project" && output == "host.rilshm"
    ));
}

#[test]
fn parses_compile_and_library_cache_dir_flags() {
    let default_compile = Cli::try_parse_from(["rils", "compile"]).expect("parse default compile");
    assert!(matches!(
        default_compile.command,
        CliCommand::Compile {
            input,
            output: None,
            ..
        } if input == "."
    ));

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
        CliCommand::Compile {
            strip: true,
            cache_dir: Some(dir),
            input,
            output,
            prune: false,
            prune_library: false,
            keep_exports,
            keep_traits,
        } if dir == std::path::Path::new(".rils/cache")
            && input == "src/main.rils"
            && output.as_deref() == Some("out.rilsbc")
            && keep_exports.is_empty()
            && keep_traits.is_empty()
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
        CliCommand::Library {
            command: super::LibraryCommand::Compile {
                cache_dir: Some(dir),
                prune: false,
                ..
            }
        } if dir == std::path::Path::new("Library/RilsCache")
    ));
}

#[test]
fn parses_compile_and_library_prune_flags() {
    let exec_cli = Cli::try_parse_from([
        "rils",
        "compile",
        "src/main.rils",
        "--prune",
        "--keep-export",
        "api_live",
        "--keep-export",
        "game::tick",
        "--keep-trait",
        "Behavior",
    ])
    .expect("parse compile --prune");
    assert!(matches!(
        exec_cli.command,
        CliCommand::Compile {
            prune: true,
            prune_library: false,
            keep_exports,
            keep_traits,
            ..
        } if keep_exports == ["api_live", "game::tick"] && keep_traits == ["Behavior"]
    ));

    let lib_mode_cli = Cli::try_parse_from([
        "rils",
        "compile",
        "src/lib.rils",
        "--prune-library",
        "--keep-trait",
        "Behavior",
    ])
    .expect("parse compile --prune-library");
    assert!(matches!(
        lib_mode_cli.command,
        CliCommand::Compile {
            prune: false,
            prune_library: true,
            keep_traits,
            ..
        } if keep_traits == ["Behavior"]
    ));

    let lib_cmd = Cli::try_parse_from([
        "rils",
        "library",
        "compile",
        ".",
        "--prune",
        "--keep-trait",
        "Behavior",
    ])
    .expect("parse library compile --prune");
    assert!(matches!(
        lib_cmd.command,
        CliCommand::Library {
            command: super::LibraryCommand::Compile {
                prune: true,
                keep_traits,
                ..
            }
        } if keep_traits == ["Behavior"]
    ));

    assert!(
        Cli::try_parse_from(["rils", "compile", "a.rils", "--prune", "--prune-library"]).is_err()
    );
    assert!(Cli::try_parse_from(["rils", "compile", "a.rils", "--keep-export", "api"]).is_err());
}

#[test]
fn parses_run_std_permission_flags_and_rejects_conflicts() {
    let allow = Cli::try_parse_from(["rils", "run", "--allow-std", "io,fs", "app.rils"])
        .expect("parse --allow-std");
    assert!(matches!(
        allow.command,
        CliCommand::Run(run)
            if run.allow_std.as_deref() == Some("io,fs") && run.deny_std.is_none()
    ));

    let deny = Cli::try_parse_from(["rils", "run", "app.rilsbc", "--deny-std", "std::process"])
        .expect("parse --deny-std");
    assert!(matches!(
        deny.command,
        CliCommand::Run(run)
            if run.deny_std.as_deref() == Some("std::process") && run.allow_std.is_none()
    ));

    assert!(
        Cli::try_parse_from([
            "rils",
            "run",
            "--allow-std",
            "io",
            "--deny-std",
            "process",
            "app.rils"
        ])
        .is_err()
    );
}
