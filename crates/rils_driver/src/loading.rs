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
use rils_project::{ModuleFileLookup, ParentModuleKind, Project, ProjectError};

use crate::{DriverError, ProjectSources, mod_tree};

pub fn discover_entry_project(path: &Path) -> Result<Project, ProjectError> {
    Project::discover_configured(path, None)?
        .map(Ok)
        .unwrap_or_else(|| Project::for_legacy_entry(path))
}

struct ExternalModuleLoader<'a> {
    native_macros: &'a [NativeMacroDefinition],
    loading: &'a mut HashSet<PathBuf>,
    generated: &'a mut Vec<rils_frontend::SourceFile>,
    sources: &'a mut ProjectSources,
}

impl ExternalModuleLoader<'_> {
    fn load(
        &mut self,
        statements: &mut [Stmt],
        parent_file: &Path,
        parent_kind: ParentModuleKind,
        inline_ancestors: &mut Vec<String>,
    ) -> Result<(), DriverError> {
        for statement in statements {
            let Stmt::Module {
                name,
                statements,
                name_span,
                ..
            } = statement
            else {
                continue;
            };
            if let Some(statements) = statements {
                inline_ancestors.push(name.clone());
                self.load(statements, parent_file, parent_kind, inline_ancestors)?;
                inline_ancestors.pop();
                continue;
            }

            let path = match rils_project::resolve_child_module_file(
                parent_file,
                parent_kind,
                inline_ancestors,
                &[],
                name,
            ) {
                ModuleFileLookup::Found(path) => path,
                ModuleFileLookup::Missing { candidates } => {
                    return Err(DriverError::message(
                        format!(
                            "cannot find module `{name}`; expected {}",
                            mod_tree::format_candidates(&candidates)
                        ),
                        *name_span,
                    ));
                }
                ModuleFileLookup::Ambiguous { candidates } => {
                    return Err(DriverError::message(
                        format!(
                            "module `{name}` is provided by both {}",
                            mod_tree::format_candidates(&candidates)
                        ),
                        *name_span,
                    ));
                }
            };
            let canonical = path
                .canonicalize()
                .map_err(|error| load_error(&path, error))?;
            if !self.loading.insert(canonical.clone()) {
                return Err(DriverError::message(
                    format!("cyclic module load detected at `{}`", path.display()),
                    *name_span,
                ));
            }
            let source = fs::read_to_string(&path).map_err(|error| load_error(&path, error))?;
            let source_id = self.sources.register_source(&path, &source);
            let mut module = self.sources.parse(source_id, self.native_macros)?;
            if source_file::kind(&module) == FileKind::Script {
                return Err(DriverError::message(
                    format!("cannot import script `{}` as a module", path.display()),
                    *name_span,
                ));
            }
            let child_kind = if path.file_name().is_some_and(|f| f == "mod.rils") {
                ParentModuleKind::DirectoryMod
            } else {
                ParentModuleKind::FileMod
            };
            let mut child_inline = Vec::new();
            self.load(&mut module.statements, &path, child_kind, &mut child_inline)?;
            self.generated.extend(module.generated_sources);
            self.loading.remove(&canonical);
            *statements = Some(module.statements);
        }
        Ok(())
    }
}

pub fn load_file_modules(
    program: &mut Program,
    entry_path: &Path,
    project: &Project,
    native_macros: &[NativeMacroDefinition],
    sources: &mut ProjectSources,
    require_entry: bool,
) -> Result<(), DriverError> {
    if project.manifest_path().is_none() {
        let mut loading = HashSet::new();
        if let Ok(canonical) = entry_path.canonicalize() {
            loading.insert(canonical);
        }
        let mut inline_ancestors = Vec::new();
        let mut loader = ExternalModuleLoader {
            native_macros,
            loading: &mut loading,
            generated: &mut program.generated_sources,
            sources,
        };
        loader.load(
            &mut program.statements,
            entry_path,
            ParentModuleKind::CrateRoot,
            &mut inline_ancestors,
        )?;
        if require_entry {
            let source = sources.source_id(entry_path).expect("registered entry");
            source_file::prepare_entry(program, source, true)
                .map_err(|error| DriverError::message(error.message, error.span))?;
        }
        sources.push_root_program(program.clone());
        return Ok(());
    }

    let entry_source = sources.source_id(entry_path).expect("registered entry");
    let entry_is_prelude = project.prelude().is_some_and(|prelude_path| {
        crate::sources::source_path_key(prelude_path) == crate::sources::source_path_key(entry_path)
    });
    if !project.contains_source_file(entry_path) && !entry_is_prelude {
        return Err(message(format!(
            "entry script `{}` is outside the src roots configured by `{}`",
            entry_path.display(),
            project.manifest_path().unwrap().display()
        )));
    }

    let mut entry_program = program.clone();
    let entry_kind = source_file::kind(program);
    if require_entry {
        source_file::prepare_entry(&mut entry_program, entry_source, false)
            .map_err(|error| DriverError::message(error.message, error.span))?;
    }

    let mut dep_preludes = Vec::new();
    let mut prelude_programs = Vec::new();
    if entry_is_prelude {
        validate_prelude(program, entry_path)?;
        prelude_programs.push(entry_program.clone());
    } else if let Some(prelude_path) = project.prelude() {
        let source =
            fs::read_to_string(prelude_path).map_err(|error| load_error(prelude_path, error))?;
        let source_id = sources.register_source(prelude_path, &source);
        let prelude = sources.parse(source_id, native_macros)?;
        validate_prelude(&prelude, prelude_path)?;
        prelude_programs.push(prelude);
    }
    for dependency in project.dependencies() {
        let Some(prelude_path) = dependency.prelude.as_deref() else {
            continue;
        };
        let source =
            fs::read_to_string(prelude_path).map_err(|error| load_error(prelude_path, error))?;
        let source_id = sources.register_source(prelude_path, &source);
        let prelude = sources.parse(source_id, native_macros)?;
        validate_prelude(&prelude, prelude_path)?;
        dep_preludes.push((source_id, dependency.name.as_str()));
        prelude_programs.push(prelude);
    }

    let loaded = mod_tree::load_project_mod_trees(
        mod_tree::EntryModuleInput {
            path: entry_path,
            source_id: entry_source,
            program: entry_program,
            changed: true,
            is_prelude: entry_is_prelude,
        },
        project,
        native_macros,
        sources,
    )?;

    let desired_modules: Vec<(&str, rils_frontend::SourceId, Option<&str>)> = loaded
        .modules
        .iter()
        .filter(|module| !(module.is_entry && entry_kind == FileKind::Script && !require_entry))
        .map(|module| {
            (
                module.module_path.as_str(),
                module.source_id,
                module.package.as_deref(),
            )
        })
        .collect();
    sources.sync_module_topology(project.name(), &desired_modules, &dep_preludes);
    if require_entry {
        sources.set_entry_source(entry_source);
    }
    for prelude in prelude_programs {
        sources.push_root_program(prelude);
    }
    for module in loaded.modules {
        if module.is_entry && entry_kind == FileKind::Script {
            sources.mark_script(&module.module_path, &module.path);
            if !require_entry {
                continue;
            }
        }
        sources.set_module_program(module.source_id, module.program);
    }
    Ok(())
}

pub(crate) fn validate_prelude(program: &Program, path: &Path) -> Result<(), DriverError> {
    if source_file::kind(program) == FileKind::Script {
        return Err(DriverError::message(
            format!("cannot import script `{}` as a prelude", path.display()),
            program.statements.first().unwrap().span(),
        ));
    }
    reject_prelude_external_modules(&program.statements)
}

fn reject_prelude_external_modules(statements: &[Stmt]) -> Result<(), DriverError> {
    for statement in statements {
        if let Stmt::Module {
            name,
            statements: None,
            span,
            ..
        } = statement
        {
            return Err(DriverError::message(
                format!(
                    "external `mod {name};` declarations are not supported in `prelude.rils`; declare modules in `lib.rils`"
                ),
                *span,
            ));
        }
        if let Stmt::Module {
            statements: Some(statements),
            ..
        } = statement
        {
            reject_prelude_external_modules(statements)?;
        }
    }
    Ok(())
}

fn load_error(path: &Path, error: impl std::fmt::Display) -> DriverError {
    message(format!(
        "failed to load module `{}`: {error}",
        path.display()
    ))
}

fn message(message: String) -> DriverError {
    DriverError::message(message, Span::default())
}
