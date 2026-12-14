use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use rils::{BytecodeHost, BytecodeModule, Engine, ExecutionLimits, Project, RilsValue};

use crate::args::RunArgs;

pub(super) fn run(options: RunArgs, limits: ExecutionLimits) -> Result<(), String> {
    let path = options.path.as_deref().unwrap_or(Path::new("."));
    let value = if path.is_dir() {
        run_source(&project_entry(path)?.0, &options.args, limits)
    } else if path
        .extension()
        .is_some_and(|extension| extension == "rils")
    {
        run_source(path, &options.args, limits)
    } else {
        run_bytecode(path, &options.args, limits)
    }?;

    if options.print_result && !value.is_unit() {
        writeln!(io::stdout().lock(), "{value}")
            .map_err(|error| format!("failed to print execution result: {error}"))?;
    }
    Ok(())
}

pub(super) fn project_entry(directory: &Path) -> Result<(PathBuf, Option<String>), String> {
    let manifest = directory.join("rils.toml");
    if manifest.is_file() {
        let project = Project::from_file(&manifest)
            .map_err(|error| format!("failed to load `{}`: {error}", manifest.display()))?;
        let entry = project
            .source_roots()
            .iter()
            .map(|root| root.join("main.rils"))
            .find(|entry| entry.is_file())
            .ok_or_else(|| format!("project `{}` has no main.rils entry point", project.name()))?;
        return Ok((entry, Some(project.name().to_owned())));
    }
    let entry = directory.join("main.rils");
    if entry.is_file() {
        Ok((entry, None))
    } else {
        Err(format!(
            "no main.rils entry point in `{}`; specify an entry file",
            directory.display()
        ))
    }
}

fn run_source(path: &Path, args: &[String], limits: ExecutionLimits) -> Result<RilsValue, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("failed to read `{}`: {error}", path.display()))?;
    let mut engine = Engine::new();
    engine.set_execution_limits(limits);
    engine
        .set_args(std::iter::once(path.to_string_lossy().into_owned()).chain(args.iter().cloned()));
    engine
        .eval_file(path)
        .map_err(|error| error.render(&path.to_string_lossy(), &source))
}

fn run_bytecode(
    path: &Path,
    args: &[String],
    limits: ExecutionLimits,
) -> Result<RilsValue, String> {
    let module = BytecodeModule::read_file(path).map_err(|error| error.to_string())?;
    let mut host = BytecodeHost::standard();
    host.enable_standard_io()?;
    host.set_args(std::iter::once(path.to_string_lossy().into_owned()).chain(args.iter().cloned()));
    module
        .execute_with_host_and_limits(&host, limits)
        .map_err(|error| {
            if let Some(name) = module.source_name(error.span.source) {
                format!("{error} at {name}:{}..{}", error.span.start, error.span.end)
            } else {
                error.to_string()
            }
        })
}
