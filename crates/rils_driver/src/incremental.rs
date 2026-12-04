//! Incremental project source synchronization for persistent `ProjectSources` sessions.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use rils_frontend::{
    Span,
    ast::{Program, Stmt},
    macros::NativeMacroDefinition,
    source_file::{self, FileKind},
};
use rils_project::Project;

use crate::{
    DriverError, ProjectSources,
    loading::{reject_external_module_declarations, validate_prelude},
};

/// Result of synchronizing a project's source files into a persistent [`ProjectSources`].
#[derive(Clone, Debug, Default)]
pub struct SyncReport {
    pub total_files: usize,
    pub reparsed_files: usize,
    pub any_changed: bool,
    pub executable: bool,
    pub entry_is_script: bool,
    pub entry_first_span: Option<Span>,
    pub input_files: Vec<PathBuf>,
}

/// Synchronizes all source files for `project` / `entry_path` into a reusable [`ProjectSources`],
/// skipping re-parsing and syntax re-insertion for unchanged modules so `SourceDatabase` and
/// `ModuleCache` preserve cached results across incremental builds.
pub fn sync_file_modules(
    entry_path: &Path,
    project: &Project,
    native_macros: &[NativeMacroDefinition],
    sources: &mut ProjectSources,
    require_entry: bool,
    install_bytecode_builtin_impls: bool,
) -> Result<SyncReport, DriverError> {
    let mut report = SyncReport::default();
    if let Some(manifest) = project.manifest_path() {
        report.input_files.push(manifest.to_path_buf());
    }
    for manifest in project.host_manifests() {
        report.input_files.push(manifest.clone());
    }

    let entry_text = fs::read_to_string(entry_path).map_err(|error| {
        DriverError::message(
            format!("failed to load `{}`: {error}", entry_path.display()),
            Span::default(),
        )
    })?;

    if project.manifest_path().is_none() {
        return sync_legacy_modules(
            entry_path,
            &entry_text,
            project,
            native_macros,
            sources,
            require_entry,
            install_bytecode_builtin_impls,
            report,
        );
    }

    let topo_changed = sources.sync_project_topology(project);
    let (entry_source, entry_changed) = sources.sync_source(entry_path, &entry_text);
    report.total_files += 1;
    report.input_files.push(entry_path.to_path_buf());

    let entry_module = project.module_for_file(entry_path);
    let entry_is_prelude = project.prelude().is_some_and(|prelude_path| {
        prelude_path == entry_path
            || entry_path.canonicalize().is_ok_and(|entry_path| {
                prelude_path
                    .canonicalize()
                    .is_ok_and(|path| path == entry_path)
            })
    });
    if entry_module.is_none() && !entry_is_prelude {
        return Err(DriverError::message(
            format!(
                "entry script `{}` is outside the src roots configured by `{}`",
                entry_path.display(),
                project.manifest_path().unwrap().display()
            ),
            Span::default(),
        ));
    }

    let mut roots_changed = topo_changed
        || !sources.has_roots()
        || (install_bytecode_builtin_impls && !sources.has_bytecode_builtin_impls());
    let mut prelude_programs: Vec<(PathBuf, Program)> = Vec::new();

    // Parse entry only when needed (note: SourceDatabase caches the parse for unchanged text).
    let entry_program_raw = sources.parse(entry_source, native_macros)?;
    let entry_kind = source_file::kind(&entry_program_raw);
    let executable = require_entry && source_file::has_entry(&entry_program_raw);
    report.executable = executable;
    report.entry_is_script = entry_kind == FileKind::Script;
    report.entry_first_span = entry_program_raw.statements.first().map(Stmt::span);
    if executable {
        sources.set_entry_source(entry_source);
    }

    if entry_changed {
        report.reparsed_files += 1;
        report.any_changed = true;
    }

    if entry_is_prelude {
        if entry_changed || roots_changed {
            reject_external_module_declarations(&entry_program_raw.statements)?;
            validate_prelude(&entry_program_raw, entry_path)?;
            let mut prepared = entry_program_raw.clone();
            if executable {
                source_file::prepare_entry(&mut prepared, entry_source, false)
                    .map_err(|error| DriverError::message(error.message, error.span))?;
            }
            prelude_programs.push((entry_path.to_path_buf(), prepared));
            roots_changed = true;
        }
    } else if let Some(prelude_path) = project.prelude() {
        let text = fs::read_to_string(prelude_path).map_err(|error| {
            DriverError::message(
                format!(
                    "failed to load module `{}`: {error}",
                    prelude_path.display()
                ),
                Span::default(),
            )
        })?;
        let (prelude_id, changed) = sources.sync_source(prelude_path, &text);
        report.total_files += 1;
        report.input_files.push(prelude_path.to_path_buf());
        if changed {
            report.reparsed_files += 1;
            report.any_changed = true;
            roots_changed = true;
        }
        let prelude = sources.parse(prelude_id, native_macros)?;
        validate_prelude(&prelude, prelude_path)?;
        prelude_programs.push((prelude_path.to_path_buf(), prelude));
    }

    for dependency in project.dependencies() {
        let Some(prelude_path) = dependency.prelude.as_deref() else {
            continue;
        };
        let text = fs::read_to_string(prelude_path).map_err(|error| {
            DriverError::message(
                format!(
                    "failed to load module `{}`: {error}",
                    prelude_path.display()
                ),
                Span::default(),
            )
        })?;
        let (prelude_id, changed) = sources.sync_source(prelude_path, &text);
        report.total_files += 1;
        report.input_files.push(prelude_path.to_path_buf());
        if changed {
            report.reparsed_files += 1;
            report.any_changed = true;
            roots_changed = true;
        }
        let prelude = sources.parse(prelude_id, native_macros)?;
        validate_prelude(&prelude, prelude_path)?;
        prelude_programs.push((prelude_path.to_path_buf(), prelude));
    }

    if roots_changed {
        sources.clear_roots();
        for (_, prelude) in prelude_programs {
            sources.push_root_program(prelude);
        }
        if install_bytecode_builtin_impls {
            sources.ensure_bytecode_builtin_impls();
        }
    }

    if topo_changed {
        sources.clear_scripts();
        report.any_changed = true;
    }

    for file in project.modules() {
        let file_source = sources
            .source_id(&file.path)
            .expect("project modules were registered before syncing");
        if file_source == entry_source {
            if entry_kind == FileKind::Script {
                sources.mark_script(&file.module_path, &file.path);
                if !executable {
                    continue;
                }
            }
            if entry_changed || topo_changed || !sources.has_module_program(file_source) {
                reject_external_module_declarations(&entry_program_raw.statements)?;
                let mut prepared = entry_program_raw.clone();
                if executable {
                    source_file::prepare_entry(&mut prepared, entry_source, false)
                        .map_err(|error| DriverError::message(error.message, error.span))?;
                }
                sources.set_module_program(file_source, prepared);
            }
            continue;
        }

        let text = fs::read_to_string(&file.path).map_err(|error| {
            DriverError::message(
                format!("failed to load module `{}`: {error}", file.path.display()),
                Span::default(),
            )
        })?;
        let (src_id, changed) = sources.sync_source(&file.path, &text);
        report.total_files += 1;
        report.input_files.push(file.path.clone());
        if changed {
            report.reparsed_files += 1;
            report.any_changed = true;
        }
        if !changed && !topo_changed && sources.has_module_program(src_id) {
            continue;
        }
        let program = sources.parse(src_id, native_macros)?;
        if source_file::kind(&program) == FileKind::Script {
            sources.mark_script(&file.module_path, &file.path);
            continue;
        }
        reject_external_module_declarations(&program.statements)?;
        sources.set_module_program(src_id, program);
    }

    Ok(report)
}

#[allow(clippy::too_many_arguments)]
fn sync_legacy_modules(
    entry_path: &Path,
    entry_text: &str,
    project: &Project,
    native_macros: &[NativeMacroDefinition],
    sources: &mut ProjectSources,
    require_entry: bool,
    install_bytecode_builtin_impls: bool,
    mut report: SyncReport,
) -> Result<SyncReport, DriverError> {
    let topo_changed = sources.sync_project_topology(project);
    let (entry_id, entry_changed) = sources.sync_source(entry_path, entry_text);
    report.total_files += 1;
    report.input_files.push(entry_path.to_path_buf());
    if entry_changed {
        report.reparsed_files += 1;
        report.any_changed = true;
    }

    // Walk external `mod name;` dependencies to detect changes across the entire tree.
    let base = entry_path.parent().unwrap_or_else(|| Path::new("."));
    let mut visited = HashSet::new();
    if let Ok(canonical) = entry_path.canonicalize() {
        visited.insert(canonical);
    }
    let mut entry_program = sources.parse(entry_id, native_macros)?;
    let executable = require_entry && source_file::has_entry(&entry_program);
    report.executable = executable;
    report.entry_is_script = source_file::kind(&entry_program) == FileKind::Script;
    report.entry_first_span = entry_program.statements.first().map(Stmt::span);
    let mut external_changed = false;
    collect_legacy_module_changes(
        &entry_program.statements,
        base,
        native_macros,
        &mut visited,
        sources,
        &mut report,
        &mut external_changed,
    )?;

    let needs_reload = topo_changed
        || entry_changed
        || external_changed
        || !sources.has_roots()
        || (install_bytecode_builtin_impls && !sources.has_bytecode_builtin_impls());

    if needs_reload {
        report.any_changed = true;
        sources.clear_roots();
        crate::load_file_modules(
            &mut entry_program,
            entry_path,
            project,
            native_macros,
            sources,
            executable,
        )?;
        if install_bytecode_builtin_impls {
            sources.ensure_bytecode_builtin_impls();
        }
    }

    Ok(report)
}

fn collect_legacy_module_changes(
    statements: &[Stmt],
    base: &Path,
    native_macros: &[NativeMacroDefinition],
    loading: &mut HashSet<PathBuf>,
    sources: &mut ProjectSources,
    report: &mut SyncReport,
    any_changed: &mut bool,
) -> Result<(), DriverError> {
    for statement in statements {
        let Stmt::Module {
            name, statements, ..
        } = statement
        else {
            continue;
        };
        if let Some(statements) = statements {
            collect_legacy_module_changes(
                statements,
                base,
                native_macros,
                loading,
                sources,
                report,
                any_changed,
            )?;
            continue;
        }
        let flat = base.join(format!("{name}.rils"));
        let nested = base.join(name.as_str()).join("mod.rils");
        let path = if flat.is_file() {
            flat
        } else if nested.is_file() {
            nested
        } else {
            return Err(DriverError::message(
                format!(
                    "cannot find module `{name}`; expected `{}` or `{}`",
                    flat.display(),
                    nested.display()
                ),
                Span::default(),
            ));
        };
        let canonical = path.canonicalize().map_err(|error| {
            DriverError::message(
                format!("failed to load module `{}`: {error}", path.display()),
                Span::default(),
            )
        })?;
        if !loading.insert(canonical.clone()) {
            return Err(DriverError::message(
                format!("cyclic module load detected at `{}`", path.display()),
                Span::default(),
            ));
        }
        let text = fs::read_to_string(&path).map_err(|error| {
            DriverError::message(
                format!("failed to load module `{}`: {error}", path.display()),
                Span::default(),
            )
        })?;
        let (src_id, changed) = sources.sync_source(&path, &text);
        report.total_files += 1;
        report.input_files.push(path.clone());
        if changed {
            report.reparsed_files += 1;
            *any_changed = true;
        }
        let module = sources.parse(src_id, native_macros)?;
        collect_legacy_module_changes(
            &module.statements,
            path.parent().unwrap_or(base),
            native_macros,
            loading,
            sources,
            report,
            any_changed,
        )?;
        loading.remove(&canonical);
    }
    Ok(())
}
