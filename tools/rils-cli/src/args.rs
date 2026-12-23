use clap::{Args, Parser, Subcommand};
use std::{num::NonZeroUsize, path::PathBuf};

#[derive(Debug, Parser)]
#[command(
    name = "rils",
    version,
    about = "Command-line tooling for the Rils scripting language"
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: CliCommand,

    /// Limit execution steps per invocation (default: platform maximum).
    #[arg(long, global = true, value_name = "STEPS")]
    pub(crate) max_steps: Option<NonZeroUsize>,
}

impl Cli {
    pub(crate) fn execution_limits(&self) -> rils::ExecutionLimits {
        rils::ExecutionLimits {
            max_steps: self.max_steps.map_or(usize::MAX, NonZeroUsize::get),
            ..rils::ExecutionLimits::default()
        }
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum CliCommand {
    /// Start an interactive Rils session.
    Repl,
    /// Compile a script file or project directory into a `.rilsbc` bytecode module.
    Compile {
        /// Script file, project directory, or `rils.toml` manifest (defaults to the current directory).
        #[arg(default_value = ".", value_name = "PATH")]
        input: String,
        #[arg(short, long, value_name = "OUTPUT")]
        output: Option<String>,
        /// Omit internal diagnostic symbols and source locations.
        #[arg(long)]
        strip: bool,
        /// Enable persistent incremental compilation cache in this directory.
        #[arg(long, value_name = "DIR")]
        cache_dir: Option<PathBuf>,
        /// Prune unreachable functions, types, data slots, and imports starting from entry
        /// plus any `--keep-export` / `--keep-trait` roots (closed-world executable mode).
        #[arg(long, conflicts_with = "prune_library")]
        prune: bool,
        /// Prune unreachable private items while retaining entry and all exported `pub fn`s
        /// (library / host multi-entry mode).
        #[arg(long, conflicts_with = "prune")]
        prune_library: bool,
        /// Retain an exported function as an additional root when `--prune` is enabled.
        #[arg(long = "keep-export", value_name = "NAME", requires = "prune")]
        keep_exports: Vec<String>,
        /// Retain trait implementations matching this trait name as host-discoverable roots
        /// when `--prune` or `--prune-library` is enabled.
        #[arg(long = "keep-trait", value_name = "TRAIT")]
        keep_traits: Vec<String>,
    },
    Verify {
        path: String,
    },
    /// Run a script, bytecode file or project.
    Run(RunArgs),
    Library {
        #[command(subcommand)]
        command: LibraryCommand,
    },
    HostManifest {
        #[command(subcommand)]
        command: HostManifestCommand,
    },
}

#[derive(Debug, Args)]
pub(crate) struct RunArgs {
    /// Script, bytecode file or project directory (defaults to the current directory).
    #[arg(value_name = "PATH")]
    pub(crate) path: Option<PathBuf>,

    /// Print the non-unit return value after successful execution.
    #[arg(long)]
    pub(crate) print_result: bool,

    /// Execute `.rils` source files with the AST reference interpreter instead of compiling to bytecode.
    #[arg(long)]
    pub(crate) interpreter: bool,

    /// Allow only the listed standard-library capabilities (comma-separated, e.g. `std::io,std::fs` or `io,fs`, or `none`).
    /// Overrides any `[permissions]` table in `rils.toml`.
    #[arg(long = "allow-std", value_name = "LIST", conflicts_with = "deny_std")]
    pub(crate) allow_std: Option<String>,

    /// Deny the listed standard-library capabilities (comma-separated, e.g. `std::process,std::fs` or `process,fs`).
    /// Overrides any `[permissions]` table in `rils.toml`.
    #[arg(long = "deny-std", value_name = "LIST", conflicts_with = "allow_std")]
    pub(crate) deny_std: Option<String>,

    /// Arguments forwarded to the script via `std::env::args()` (pass after `--`).
    #[arg(last = true, value_name = "ARG")]
    pub(crate) args: Vec<String>,
}

#[derive(Debug, Args)]
pub(crate) struct OutputCommand {
    pub(crate) input: String,

    #[arg(short, long, value_name = "OUTPUT")]
    pub(crate) output: Option<String>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum LibraryCommand {
    Compile {
        #[command(flatten)]
        output: OutputCommand,
        /// Enable persistent incremental compilation cache in this directory.
        #[arg(long, value_name = "DIR")]
        cache_dir: Option<PathBuf>,
        /// Prune unreachable private functions, types, data slots, and imports while retaining
        /// all exported `pub fn`s.
        #[arg(long)]
        prune: bool,
        /// Retain trait implementations matching this trait name as host-discoverable roots
        /// when `--prune` is enabled.
        #[arg(long = "keep-trait", value_name = "TRAIT", requires = "prune")]
        keep_traits: Vec<String>,
    },
    Verify {
        path: String,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum HostManifestCommand {
    Compile(OutputCommand),
    ExportJson(OutputCommand),
    Link {
        input: String,

        #[arg(short, long, value_name = "OUTPUT")]
        output: String,
    },
}

#[cfg(test)]
#[path = "../tests/unit/args.rs"]
mod tests;
