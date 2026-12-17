use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::Parser;
use rils::{BytecodeModule, HostContract, RilsLibrary};

use crate::args::{Cli, CliCommand, HostManifestCommand, LibraryCommand};

mod execution;

pub(crate) fn run(arguments: Vec<String>) -> ExitCode {
    let cli = Cli::try_parse_from(std::iter::once("rils".to_owned()).chain(arguments))
        .unwrap_or_else(|error| error.exit());
    let limits = cli.execution_limits();
    match cli.command {
        CliCommand::Run(options) => match execution::run(options, limits) {
            Ok(execution::RunOutcome::Completed) => ExitCode::SUCCESS,
            Ok(execution::RunOutcome::Exit(code)) => ExitCode::from(code as u8),
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        CliCommand::Repl => crate::repl::run(limits),
        CliCommand::Compile {
            input,
            output,
            strip,
            cache_dir,
            prune,
            prune_library,
            keep_exports,
            keep_traits,
        } => {
            let prune_options = if prune {
                Some(
                    rils::PruneOptions::executable()
                        .with_keep_exports(keep_exports)
                        .with_keep_traits(keep_traits),
                )
            } else if prune_library {
                Some(rils::PruneOptions::library().with_keep_traits(keep_traits))
            } else if !keep_traits.is_empty() {
                eprintln!("`--keep-trait` requires `--prune` or `--prune-library`");
                return ExitCode::FAILURE;
            } else {
                None
            };
            compile_file(
                &input,
                output.as_deref(),
                strip,
                cache_dir.as_deref(),
                prune_options.as_ref(),
            )
        }
        CliCommand::Verify { path } => verify_bytecode(&path),
        CliCommand::Library { command } => match command {
            LibraryCommand::Compile {
                output,
                cache_dir,
                prune,
                keep_traits,
            } => {
                let prune_options =
                    prune.then(|| rils::PruneOptions::library().with_keep_traits(keep_traits));
                compile_library(
                    &output.input,
                    output.output.as_deref(),
                    cache_dir.as_deref(),
                    prune_options.as_ref(),
                )
            }
            LibraryCommand::Verify { path } => verify_library(&path),
        },
        CliCommand::HostManifest { command } => match command {
            HostManifestCommand::Compile(command) => {
                compile_host_manifest(&command.input, command.output.as_deref())
            }
            HostManifestCommand::ExportJson(command) => {
                export_host_manifest_json(&command.input, command.output.as_deref())
            }
            HostManifestCommand::Link { input, output } => link_host_manifests(&input, &output),
        },
    }
}

fn compile_library(
    input: &str,
    output: Option<&str>,
    cache_dir: Option<&Path>,
    prune: Option<&rils::PruneOptions>,
) -> ExitCode {
    let library = match cache_dir {
        Some(dir) => rils::compile_library_cached(input, dir).map(|out| out.library),
        None => rils::compile_library(input),
    };
    let library = match library {
        Ok(library) => library,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let library = match prune {
        Some(options) => match library.prune(options) {
            Ok(pruned) => pruned,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        },
        None => library,
    };
    let output = output.map(PathBuf::from).unwrap_or_else(|| {
        let input = Path::new(input);
        let directory = if input.is_dir() {
            input
        } else {
            input.parent().unwrap_or_else(|| Path::new("."))
        };
        directory.join(format!("{}.rilslib", library.name()))
    });
    if cache_dir.is_some() {
        let bytes = match library.to_bytes() {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        };
        return write_output_if_changed(&output, &bytes);
    }
    match library.write_file(&output) {
        Ok(()) => {
            println!("wrote {}", output.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn verify_library(path: &str) -> ExitCode {
    match RilsLibrary::read_file(path) {
        Ok(library) => {
            println!(
                "verified {path}: library `{}`, {} functions, {} instructions",
                library.name(),
                library.module().function_count(),
                library.module().instruction_count()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn link_host_manifests(input: &str, output: &str) -> ExitCode {
    let input = Path::new(input);
    let paths = if input.is_file() && input.file_name().is_some_and(|name| name == "rils.toml") {
        rils::Project::from_file(input).map(|project| project.host_manifests().to_vec())
    } else if input.is_dir() {
        let configured = input.join("rils.toml");
        if configured.is_file() {
            rils::Project::from_file(configured).map(|project| project.host_manifests().to_vec())
        } else {
            rils::Project::discover_manifest_directory(input)
        }
    } else {
        Err(rils::ProjectError {
            message: format!(
                "`{}` is not a manifest directory or rils.toml",
                input.display()
            ),
        })
    };
    let paths = match paths {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("failed to discover host manifest fragments: {error}");
            return ExitCode::FAILURE;
        }
    };
    if paths.is_empty() {
        eprintln!("no .rilshm fragments found for `{}`", input.display());
        return ExitCode::FAILURE;
    }
    let mut linked: Option<HostContract> = None;
    for path in &paths {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("failed to read `{}`: {error}", path.display());
                return ExitCode::FAILURE;
            }
        };
        let fragment = match HostContract::from_manifest_bytes(&bytes) {
            Ok(fragment) => fragment,
            Err(error) => {
                eprintln!("invalid host manifest `{}`: {error}", path.display());
                return ExitCode::FAILURE;
            }
        };
        if let Some(linked) = &mut linked {
            if let Err(error) = linked.merge(&fragment) {
                eprintln!("cannot merge host manifest `{}`: {error}", path.display());
                return ExitCode::FAILURE;
            }
        } else {
            linked = Some(fragment);
        }
    }
    let linked = linked.expect("non-empty fragment list");
    let bytes = match linked.to_manifest_bytes() {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("failed to encode linked host manifest: {error}");
            return ExitCode::FAILURE;
        }
    };
    match fs::write(output, bytes) {
        Ok(()) => {
            println!(
                "linked {} fragments into {} ({})",
                paths.len(),
                output,
                linked.contract_hash()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("failed to write `{output}`: {error}");
            ExitCode::FAILURE
        }
    }
}

fn compile_host_manifest(input: &str, output: Option<&str>) -> ExitCode {
    let json = match fs::read_to_string(input) {
        Ok(json) => json,
        Err(error) => {
            eprintln!("failed to read `{input}`: {error}");
            return ExitCode::FAILURE;
        }
    };
    let contract = match HostContract::from_manifest_json(&json) {
        Ok(contract) => contract,
        Err(error) => {
            eprintln!("invalid JSON host manifest `{input}`: {error}");
            return ExitCode::FAILURE;
        }
    };
    let manifest = match contract.to_manifest_bytes() {
        Ok(manifest) => manifest,
        Err(error) => {
            eprintln!("failed to encode host manifest: {error}");
            return ExitCode::FAILURE;
        }
    };
    let output = output.map_or_else(
        || PathBuf::from(input).with_extension("rilshm"),
        PathBuf::from,
    );
    match fs::write(&output, manifest) {
        Ok(()) => {
            println!("wrote {}", output.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("failed to write `{}`: {error}", output.display());
            ExitCode::FAILURE
        }
    }
}

fn export_host_manifest_json(input: &str, output: Option<&str>) -> ExitCode {
    let bytes = match fs::read(input) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("failed to read `{input}`: {error}");
            return ExitCode::FAILURE;
        }
    };
    let contract = match HostContract::from_manifest_bytes(&bytes) {
        Ok(contract) => contract,
        Err(error) => {
            eprintln!("invalid binary host manifest `{input}`: {error}");
            return ExitCode::FAILURE;
        }
    };
    let json = match contract.to_manifest_json() {
        Ok(json) => json,
        Err(error) => {
            eprintln!("failed to encode JSON host manifest: {error}");
            return ExitCode::FAILURE;
        }
    };
    let output = output.map_or_else(
        || PathBuf::from(input).with_extension("json"),
        PathBuf::from,
    );
    match fs::write(&output, json) {
        Ok(()) => {
            println!("wrote {}", output.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("failed to write `{}`: {error}", output.display());
            ExitCode::FAILURE
        }
    }
}

fn compile_file(
    input: &str,
    output: Option<&str>,
    strip: bool,
    cache_dir: Option<&Path>,
    prune: Option<&rils::PruneOptions>,
) -> ExitCode {
    let input_path = Path::new(input);
    let (entry_path, default_output) = if input_path.is_dir() {
        let (entry, project_name) = match execution::project_entry(input_path) {
            Ok(resolved) => resolved,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        };
        let default_name = project_name.unwrap_or_else(|| "main".to_owned());
        (entry, input_path.join(format!("{default_name}.rilsbc")))
    } else if input_path.is_file()
        && input_path
            .file_name()
            .is_some_and(|name| name == "rils.toml")
    {
        let directory = input_path.parent().unwrap_or_else(|| Path::new("."));
        let (entry, project_name) = match execution::project_entry(directory) {
            Ok(resolved) => resolved,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        };
        let default_name = project_name.unwrap_or_else(|| "main".to_owned());
        (entry, directory.join(format!("{default_name}.rilsbc")))
    } else {
        (
            input_path.to_path_buf(),
            input_path.with_extension("rilsbc"),
        )
    };
    let source = match fs::read_to_string(&entry_path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("failed to read `{}`: {error}", entry_path.display());
            return ExitCode::FAILURE;
        }
    };
    let module = match cache_dir {
        Some(dir) => rils::compile_file_cached(&entry_path, dir).map(|out| out.module),
        None => rils::compile_file(&entry_path),
    };
    let module = match module {
        Ok(module) => module,
        Err(error) => {
            eprintln!("{}", error.render(&entry_path.to_string_lossy(), &source));
            return ExitCode::FAILURE;
        }
    };
    let module = match prune {
        Some(options) => match module.prune(options) {
            Ok(pruned) => pruned,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        },
        None => module,
    };
    let output = output.map_or(default_output, PathBuf::from);
    if cache_dir.is_some() {
        let bytes = if strip {
            module.to_stripped_bytes()
        } else {
            module.to_bytes()
        };
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        };
        return write_output_if_changed(&output, &bytes);
    }
    let result = if strip {
        module.write_stripped_file(&output)
    } else {
        module.write_file(&output)
    };
    match result {
        Ok(()) => {
            println!("wrote {}", output.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn write_output_if_changed(output: &Path, bytes: &[u8]) -> ExitCode {
    if fs::read(output).ok().as_deref() == Some(bytes) {
        println!("up-to-date {}", output.display());
        return ExitCode::SUCCESS;
    }
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
        && let Err(error) = fs::create_dir_all(parent)
    {
        eprintln!("failed to create `{}`: {error}", parent.display());
        return ExitCode::FAILURE;
    }
    match fs::write(output, bytes) {
        Ok(()) => {
            println!("wrote {}", output.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("failed to write `{}`: {error}", output.display());
            ExitCode::FAILURE
        }
    }
}

fn verify_bytecode(path: &str) -> ExitCode {
    match BytecodeModule::read_file(path) {
        Ok(module) => {
            println!(
                "verified {path}: {} functions, {} instructions, {} imports",
                module.function_count(),
                module.instruction_count(),
                module.imports().len()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
