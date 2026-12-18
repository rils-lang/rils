use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use rils::{
    BytecodeHost, BytecodeModule, Engine, ExecutionLimits, Project, RilsValue, StdPermissions,
};

use crate::args::RunArgs;

pub(super) enum RunOutcome {
    Completed,
    Exit(i32),
}

enum ExecutionValue {
    Value(RilsValue),
    Exit(i32),
}

fn resolve_cli_permissions(options: &RunArgs) -> Result<Option<StdPermissions>, String> {
    if let Some(raw) = options.allow_std.as_deref() {
        return StdPermissions::parse_cli_allow(raw)
            .map(Some)
            .map_err(|error| error.to_string());
    }
    if let Some(raw) = options.deny_std.as_deref() {
        return StdPermissions::parse_cli_deny(raw)
            .map(Some)
            .map_err(|error| error.to_string());
    }
    Ok(None)
}

pub(super) fn run(options: RunArgs, limits: ExecutionLimits) -> Result<RunOutcome, String> {
    let cli_permissions = resolve_cli_permissions(&options)?;
    let path = options.path.as_deref().unwrap_or(Path::new("."));
    let outcome = if path.is_dir() {
        run_source(
            &project_entry(path)?.0,
            &options.args,
            limits,
            cli_permissions.as_ref(),
            options.interpreter,
        )
    } else if path
        .extension()
        .is_some_and(|extension| extension == "rils")
    {
        run_source(
            path,
            &options.args,
            limits,
            cli_permissions.as_ref(),
            options.interpreter,
        )
    } else {
        if options.interpreter {
            return Err("`--interpreter` cannot be used with precompiled bytecode files".into());
        }
        run_bytecode(path, &options.args, limits, cli_permissions.as_ref())
    }?;

    let value = match outcome {
        ExecutionValue::Exit(code) => return Ok(RunOutcome::Exit(code)),
        ExecutionValue::Value(value) => value,
    };

    if options.print_result && !value.is_unit() {
        writeln!(io::stdout().lock(), "{value}")
            .map_err(|error| format!("failed to print execution result: {error}"))?;
    }
    Ok(RunOutcome::Completed)
}

pub(super) fn project_entry(directory: &Path) -> Result<(PathBuf, Option<String>), String> {
    let manifest = directory.join("rils.toml");
    if manifest.is_file() {
        let project = Project::from_file(&manifest)
            .map_err(|error| format!("failed to load `{}`: {error}", manifest.display()))?;
        let entry = project
            .bin_root()
            .map(Path::to_path_buf)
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

fn run_source(
    path: &Path,
    args: &[String],
    limits: ExecutionLimits,
    cli_permissions: Option<&StdPermissions>,
    use_interpreter: bool,
) -> Result<ExecutionValue, String> {
    if use_interpreter {
        return run_source_interpreted(path, args, limits, cli_permissions);
    }
    let module = rils::compile_file(path).map_err(|error| {
        if let Ok(source) = fs::read_to_string(path) {
            error.render(&path.to_string_lossy(), &source)
        } else {
            error.to_string()
        }
    })?;
    execute_bytecode_module(&module, path, args, limits, cli_permissions)
}

fn run_source_interpreted(
    path: &Path,
    args: &[String],
    limits: ExecutionLimits,
    cli_permissions: Option<&StdPermissions>,
) -> Result<ExecutionValue, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("failed to read `{}`: {error}", path.display()))?;
    let mut engine = Engine::new();
    engine.set_execution_limits(limits);
    if let Some(permissions) = cli_permissions {
        engine.set_std_permissions(permissions.clone());
    }
    engine
        .set_args(std::iter::once(path.to_string_lossy().into_owned()).chain(args.iter().cloned()));
    let value = match engine.eval_file(path) {
        Ok(value) => value,
        Err(error) => {
            if let Some(code) = error.exit_code() {
                return Ok(ExecutionValue::Exit(code));
            }
            return Err(error.render(&path.to_string_lossy(), &source));
        }
    };
    let value = report_entry_result(value, |err| {
        engine
            .format_debug(err)
            .map_err(|error| error.render(&path.to_string_lossy(), &source))
    })?;
    Ok(ExecutionValue::Value(value))
}

fn format_bytecode_error(module: &BytecodeModule, error: &rils::BytecodeError) -> String {
    if let Some(name) = module.source_name(error.span.source) {
        format!("{error} at {name}:{}..{}", error.span.start, error.span.end)
    } else {
        error.to_string()
    }
}

fn resolve_bytecode_permissions(
    path: &Path,
    cli_permissions: Option<&StdPermissions>,
) -> Result<StdPermissions, String> {
    if let Some(permissions) = cli_permissions {
        return Ok(permissions.clone());
    }
    match Project::discover_configured(path, None) {
        Ok(Some(project)) => Ok(project.std_permissions().clone()),
        Ok(None) => Ok(StdPermissions::AllowAll),
        Err(error) => Err(error.to_string()),
    }
}

fn run_bytecode(
    path: &Path,
    args: &[String],
    limits: ExecutionLimits,
    cli_permissions: Option<&StdPermissions>,
) -> Result<ExecutionValue, String> {
    let module = BytecodeModule::read_file(path).map_err(|error| error.to_string())?;
    execute_bytecode_module(&module, path, args, limits, cli_permissions)
}

fn execute_bytecode_module(
    module: &BytecodeModule,
    path: &Path,
    args: &[String],
    limits: ExecutionLimits,
    cli_permissions: Option<&StdPermissions>,
) -> Result<ExecutionValue, String> {
    if !module.is_executable() {
        return Err(
            "bytecode error: a library without an execution entry cannot run; select a script or a library with `fn main()`"
                .into(),
        );
    }
    let permissions = resolve_bytecode_permissions(path, cli_permissions)?;
    let mut host = BytecodeHost::standard();
    host.apply_std_permissions(&permissions)?;
    host.set_args(std::iter::once(path.to_string_lossy().into_owned()).chain(args.iter().cloned()));
    let linked = module
        .link(&host)
        .map_err(|error| format_bytecode_error(module, &error))?;
    let mut instance = linked
        .instantiate_with_limits(limits)
        .map_err(|error| format_bytecode_error(module, &error))?;
    let value = match instance.execute() {
        Ok(value) => value,
        Err(error) => {
            if let Some(code) = error.exit_code() {
                return Ok(ExecutionValue::Exit(code));
            }
            return Err(format_bytecode_error(module, &error));
        }
    };
    let value = report_entry_result(value, |err| {
        instance
            .format_debug(err)
            .map_err(|error| format_bytecode_error(module, &error))
    })?;
    Ok(ExecutionValue::Value(value))
}
