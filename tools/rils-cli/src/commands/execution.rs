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

fn report_entry_result(
    value: RilsValue,
    format_debug: impl FnOnce(&RilsValue) -> Result<String, String>,
) -> Result<RilsValue, String> {
    if !value.is_result_err() {
        return Ok(value);
    }
    let error_payload = match value.into_result() {
        Ok(Err(err)) => err,
        Err(other) => other
            .result_err()
            .expect("checked Result::Err must expose its payload"),
        Ok(Ok(_)) => unreachable!("checked Result::Err cannot unwrap to Ok"),
    };
    let rendered = format_debug(&error_payload)?;
    Err(format!("Error: {rendered}"))
}

fn run_source(path: &Path, args: &[String], limits: ExecutionLimits) -> Result<RilsValue, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("failed to read `{}`: {error}", path.display()))?;
    let mut engine = Engine::new();
    engine.set_execution_limits(limits);
    engine
        .set_args(std::iter::once(path.to_string_lossy().into_owned()).chain(args.iter().cloned()));
    let value = engine
        .eval_file(path)
        .map_err(|error| error.render(&path.to_string_lossy(), &source))?;
    report_entry_result(value, |err| {
        engine
            .format_debug(err)
            .map_err(|error| error.render(&path.to_string_lossy(), &source))
    })
}

fn format_bytecode_error(module: &BytecodeModule, error: &rils::BytecodeError) -> String {
    if let Some(name) = module.source_name(error.span.source) {
        format!("{error} at {name}:{}..{}", error.span.start, error.span.end)
    } else {
        error.to_string()
    }
}

fn run_bytecode(
    path: &Path,
    args: &[String],
    limits: ExecutionLimits,
) -> Result<RilsValue, String> {
    let module = BytecodeModule::read_file(path).map_err(|error| error.to_string())?;
    if !module.is_executable() {
        return Err(
            "bytecode error: a library without an execution entry cannot run; select a script or a library with `fn main()`"
                .into(),
        );
    }
    let mut host = BytecodeHost::standard();
    host.enable_standard_io()?;
    host.set_args(std::iter::once(path.to_string_lossy().into_owned()).chain(args.iter().cloned()));
    let linked = module
        .link(&host)
        .map_err(|error| format_bytecode_error(&module, &error))?;
    let mut instance = linked
        .instantiate_with_limits(limits)
        .map_err(|error| format_bytecode_error(&module, &error))?;
    let value = instance
        .execute()
        .map_err(|error| format_bytecode_error(&module, &error))?;
    report_entry_result(value, |err| {
        instance
            .format_debug(err)
            .map_err(|error| format_bytecode_error(&module, &error))
    })
}
