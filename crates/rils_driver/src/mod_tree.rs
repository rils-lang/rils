//! Explicit `mod` tree discovery and synchronization for configured Rils projects.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use rils_frontend::{
    SourceId, Span,
    ast::{Program, Stmt},
    macros::NativeMacroDefinition,
    source_file::{self, FileKind},
};
use rils_project::{ModuleFileLookup, ParentModuleKind, Project, ProjectOrigin};

use crate::{DriverError, ProjectSources, sources::source_path_key};

pub(crate) struct LoadedModule {
    pub(crate) module_path: String,
    pub(crate) path: PathBuf,
    pub(crate) source_id: SourceId,
    pub(crate) package: Option<String>,
    pub(crate) program: Program,
    pub(crate) changed: bool,
    pub(crate) is_entry: bool,
}

pub(crate) struct LoadedModTree {
    pub(crate) modules: Vec<LoadedModule>,
    pub(crate) reparsed_files: usize,
    pub(crate) total_files: usize,
    pub(crate) input_files: Vec<PathBuf>,
}

pub(crate) struct EntryModuleInput<'a> {
    pub(crate) path: &'a Path,
    pub(crate) source_id: SourceId,
    pub(crate) program: Program,
    pub(crate) changed: bool,
    pub(crate) is_prelude: bool,
}

/// Discovers and syncs all modules reachable through explicit `mod` declarations from:
/// - each direct path dependency's `lib_root` (mounted under `<dep_name>`),
/// - the project's own `lib_root` (if distinct from `entry.path` and not mounting `entry.path`),
/// - `entry.path` (mounted at `""`).
pub(crate) fn load_project_mod_trees(
    entry: EntryModuleInput<'_>,
    project: &Project,
    native_macros: &[NativeMacroDefinition],
    sources: &mut ProjectSources,
) -> Result<LoadedModTree, DriverError> {
    let EntryModuleInput {
        path: entry_path,
        source_id: entry_source,
        program: entry_program,
        changed: entry_changed,
        is_prelude: entry_is_prelude,
    } = entry;
    let mut state = TreeBuilder {
        project,
        native_macros,
        sources,
        modules: Vec::new(),
        seen_files: HashSet::new(),
        reparsed_files: usize::from(entry_changed),
        total_files: 1,
        input_files: vec![entry_path.to_path_buf()],
    };

    // 1. Load each direct dependency starting strictly at its library root (`lib.rils`).
    for dependency in project.dependencies() {
        let mut loading = HashSet::new();
        state.expand_root_file(
            &dependency.lib_root,
            vec![dependency.name.clone()],
            Some(dependency.name.clone()),
            &dependency.source_roots,
            false,
            false,
            &mut loading,
        )?;
    }

    let entry_key = source_path_key(entry_path);
    let lib_key = project.lib_root().map(source_path_key);
    let entry_is_lib = lib_key.as_ref().is_some_and(|key| key == &entry_key);
    let allow_reserved = matches!(project.origin(), ProjectOrigin::Language(_));

    // 2. Load own project targets.
    if entry_is_prelude {
        // Prelude itself is pushed as a root program by the caller; if the project also has
        // a `lib.rils`, expand that library tree at root `""`.
        if let Some(lib_root) = project.lib_root() {
            let mut loading = HashSet::new();
            state.expand_root_file(
                lib_root,
                Vec::new(),
                None,
                project.source_roots(),
                allow_reserved,
                false,
                &mut loading,
            )?;
        }
    } else if entry_is_lib {
        // Compiling/running `lib.rils` directly: mount it at root `""` and ignore `main.rils`.
        state.expand_loaded_root(
            entry_path,
            entry_source,
            entry_program,
            entry_changed,
            Vec::new(),
            None,
            project.source_roots(),
            allow_reserved,
            true,
        )?;
    } else if let Some(lib_root) = project.lib_root() {
        // Dual-target project (both `lib.rils` and `main.rils` / another entry file).
        // First expand `lib.rils` provisionally to check whether `entry_path` is a submodule
        // mounted inside `lib.rils`; if not, mount `lib.rils` as `<project.name>` and `entry_path`
        // at root `""` (Cargo bin+lib model).
        let lib_contains_entry = lib_tree_contains_file(
            lib_root,
            &entry_key,
            project.source_roots(),
            allow_reserved,
            native_macros,
            state.sources,
        )?;
        if lib_contains_entry {
            let mut loading = HashSet::new();
            state.expand_root_file(
                lib_root,
                Vec::new(),
                None,
                project.source_roots(),
                allow_reserved,
                false,
                &mut loading,
            )?;
            for module in &mut state.modules {
                if module.source_id == entry_source {
                    module.is_entry = true;
                }
            }
        } else {
            let mut loading = HashSet::new();
            state.expand_root_file(
                lib_root,
                vec![project.name().to_owned()],
                Some(project.name().to_owned()),
                project.source_roots(),
                allow_reserved,
                false,
                &mut loading,
            )?;
            state.expand_loaded_root(
                entry_path,
                entry_source,
                entry_program,
                entry_changed,
                Vec::new(),
                None,
                project.source_roots(),
                allow_reserved,
                true,
            )?;
        }
    } else {
        // Bin-only or single-entry project (e.g. `main.rils` without `lib.rils`).
        state.expand_loaded_root(
            entry_path,
            entry_source,
            entry_program,
            entry_changed,
            Vec::new(),
            None,
            project.source_roots(),
            allow_reserved,
            true,
        )?;
    }

    Ok(LoadedModTree {
        modules: state.modules,
        reparsed_files: state.reparsed_files,
        total_files: state.total_files,
        input_files: state.input_files,
    })
}

struct TreeBuilder<'a> {
    project: &'a Project,
    native_macros: &'a [NativeMacroDefinition],
    sources: &'a mut ProjectSources,
    modules: Vec<LoadedModule>,
    seen_files: HashSet<PathBuf>,
    reparsed_files: usize,
    total_files: usize,
    input_files: Vec<PathBuf>,
}

impl TreeBuilder<'_> {
    #[allow(clippy::too_many_arguments)]
    fn expand_root_file(
        &mut self,
        file_path: &Path,
        module_prefix: Vec<String>,
        package: Option<String>,
        source_roots: &[PathBuf],
        allow_reserved: bool,
        is_entry: bool,
        loading: &mut HashSet<PathBuf>,
    ) -> Result<(), DriverError> {
        let key = source_path_key(file_path);
        if !self.seen_files.insert(key.clone()) {
            return Err(DriverError::message(
                format!(
                    "module file `{}` is loaded more than once",
                    file_path.display()
                ),
                Span::default(),
            ));
        }
        let text = fs::read_to_string(file_path).map_err(|error| {
            DriverError::message(
                format!("failed to load module `{}`: {error}", file_path.display()),
                Span::default(),
            )
        })?;
        let (source_id, changed) = self.sources.sync_source(file_path, &text);
        self.total_files += 1;
        self.input_files.push(file_path.to_path_buf());
        if changed {
            self.reparsed_files += 1;
        }
        let program = self.sources.parse(source_id, self.native_macros)?;
        if !is_entry && source_file::kind(&program) == FileKind::Script {
            return Err(DriverError::message(
                format!("cannot import script `{}` as a module", file_path.display()),
                program
                    .statements
                    .first()
                    .map(Stmt::span)
                    .unwrap_or_default(),
            ));
        }
        loading.insert(key.clone());
        let statements = program.statements.clone();
        self.modules.push(LoadedModule {
            module_path: module_prefix.join("::"),
            path: file_path.to_path_buf(),
            source_id,
            package: package.clone(),
            program,
            changed,
            is_entry,
        });
        let mut prefix = module_prefix;
        let mut inline_ancestors = Vec::new();
        self.visit_mod_declarations(
            &statements,
            file_path,
            ParentModuleKind::CrateRoot,
            &mut prefix,
            &mut inline_ancestors,
            package.as_deref(),
            source_roots,
            allow_reserved,
            loading,
        )?;
        loading.remove(&key);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_loaded_root(
        &mut self,
        file_path: &Path,
        source_id: SourceId,
        program: Program,
        changed: bool,
        module_prefix: Vec<String>,
        package: Option<String>,
        source_roots: &[PathBuf],
        allow_reserved: bool,
        is_entry: bool,
    ) -> Result<(), DriverError> {
        let key = source_path_key(file_path);
        if !self.seen_files.insert(key.clone()) {
            return Err(DriverError::message(
                format!(
                    "module file `{}` is loaded more than once",
                    file_path.display()
                ),
                Span::default(),
            ));
        }
        let mut loading = HashSet::from([key]);
        let statements = program.statements.clone();
        self.modules.push(LoadedModule {
            module_path: module_prefix.join("::"),
            path: file_path.to_path_buf(),
            source_id,
            package: package.clone(),
            program,
            changed,
            is_entry,
        });
        let mut prefix = module_prefix;
        let mut inline_ancestors = Vec::new();
        self.visit_mod_declarations(
            &statements,
            file_path,
            ParentModuleKind::CrateRoot,
            &mut prefix,
            &mut inline_ancestors,
            package.as_deref(),
            source_roots,
            allow_reserved,
            &mut loading,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn visit_mod_declarations(
        &mut self,
        statements: &[Stmt],
        parent_file: &Path,
        parent_kind: ParentModuleKind,
        module_prefix: &mut Vec<String>,
        inline_ancestors: &mut Vec<String>,
        package: Option<&str>,
        source_roots: &[PathBuf],
        allow_reserved: bool,
        loading: &mut HashSet<PathBuf>,
    ) -> Result<(), DriverError> {
        for statement in statements {
            let Stmt::Module {
                name,
                name_span,
                statements,
                ..
            } = statement
            else {
                continue;
            };
            if !rils_project::is_valid_module_identifier(name, allow_reserved) {
                return Err(DriverError::message(
                    format!("invalid module name `{name}`"),
                    *name_span,
                ));
            }
            if package.is_none()
                && module_prefix.is_empty()
                && self.project.dependency(name).is_some()
            {
                return Err(DriverError::message(
                    format!("module `{name}` conflicts with dependency package `{name}`"),
                    *name_span,
                ));
            }
            if let Some(children) = statements {
                module_prefix.push(name.clone());
                inline_ancestors.push(name.clone());
                self.visit_mod_declarations(
                    children,
                    parent_file,
                    parent_kind,
                    module_prefix,
                    inline_ancestors,
                    package,
                    source_roots,
                    allow_reserved,
                    loading,
                )?;
                inline_ancestors.pop();
                module_prefix.pop();
                continue;
            }
            let child_path = match rils_project::resolve_child_module_file(
                parent_file,
                parent_kind,
                inline_ancestors,
                source_roots,
                name,
            ) {
                ModuleFileLookup::Found(path) => path,
                ModuleFileLookup::Missing { candidates } => {
                    return Err(DriverError::message(
                        format!(
                            "cannot find module `{name}`; expected {}",
                            format_candidates(&candidates)
                        ),
                        *name_span,
                    ));
                }
                ModuleFileLookup::Ambiguous { candidates } => {
                    return Err(DriverError::message(
                        format!(
                            "module `{name}` is provided by both {}",
                            format_candidates(&candidates)
                        ),
                        *name_span,
                    ));
                }
            };
            let key = source_path_key(&child_path);
            if !loading.insert(key.clone()) {
                return Err(DriverError::message(
                    format!("cyclic module load detected at `{}`", child_path.display()),
                    *name_span,
                ));
            }
            if !self.seen_files.insert(key.clone()) {
                loading.remove(&key);
                return Err(DriverError::message(
                    format!(
                        "module file `{}` is declared more than once",
                        child_path.display()
                    ),
                    *name_span,
                ));
            }
            let text = fs::read_to_string(&child_path).map_err(|error| {
                DriverError::message(
                    format!("failed to load module `{}`: {error}", child_path.display()),
                    *name_span,
                )
            })?;
            let (source_id, changed) = self.sources.sync_source(&child_path, &text);
            self.total_files += 1;
            self.input_files.push(child_path.clone());
            if changed {
                self.reparsed_files += 1;
            }
            let program = self.sources.parse(source_id, self.native_macros)?;
            if source_file::kind(&program) == FileKind::Script {
                loading.remove(&key);
                return Err(DriverError::message(
                    format!(
                        "cannot import script `{}` as a module",
                        child_path.display()
                    ),
                    *name_span,
                ));
            }
            let child_kind = if child_path.file_name().is_some_and(|f| f == "mod.rils") {
                ParentModuleKind::DirectoryMod
            } else {
                ParentModuleKind::FileMod
            };
            module_prefix.push(name.clone());
            let child_module_path = module_prefix.join("::");
            let child_statements = program.statements.clone();
            self.modules.push(LoadedModule {
                module_path: child_module_path,
                path: child_path.clone(),
                source_id,
                package: package.map(str::to_owned),
                program,
                changed,
                is_entry: false,
            });
            let mut child_inline = Vec::new();
            self.visit_mod_declarations(
                &child_statements,
                &child_path,
                child_kind,
                module_prefix,
                &mut child_inline,
                package,
                source_roots,
                allow_reserved,
                loading,
            )?;
            module_prefix.pop();
            loading.remove(&key);
        }
        Ok(())
    }
}

/// Lightweight check whether `lib_root`'s `mod` tree mounts `target_key` (used when both
/// `lib.rils` and another requested file exist in the same project).
fn lib_tree_contains_file(
    lib_root: &Path,
    target_key: &Path,
    source_roots: &[PathBuf],
    allow_reserved: bool,
    native_macros: &[NativeMacroDefinition],
    sources: &mut ProjectSources,
) -> Result<bool, DriverError> {
    let mut visited = HashSet::new();
    let mut stack = vec![(lib_root.to_path_buf(), ParentModuleKind::CrateRoot)];
    while let Some((file_path, kind)) = stack.pop() {
        let key = source_path_key(&file_path);
        if key == target_key {
            return Ok(true);
        }
        if !visited.insert(key) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&file_path) else {
            continue;
        };
        let (source_id, _) = sources.sync_source(&file_path, &text);
        let Ok(program) = sources.parse(source_id, native_macros) else {
            continue;
        };
        collect_child_paths(
            &program.statements,
            &file_path,
            kind,
            &mut Vec::new(),
            source_roots,
            allow_reserved,
            &mut stack,
        );
    }
    Ok(false)
}

fn collect_child_paths(
    statements: &[Stmt],
    parent_file: &Path,
    parent_kind: ParentModuleKind,
    inline_ancestors: &mut Vec<String>,
    source_roots: &[PathBuf],
    allow_reserved: bool,
    stack: &mut Vec<(PathBuf, ParentModuleKind)>,
) {
    for statement in statements {
        let Stmt::Module {
            name, statements, ..
        } = statement
        else {
            continue;
        };
        if !rils_project::is_valid_module_identifier(name, allow_reserved) {
            continue;
        }
        if let Some(children) = statements {
            inline_ancestors.push(name.clone());
            collect_child_paths(
                children,
                parent_file,
                parent_kind,
                inline_ancestors,
                source_roots,
                allow_reserved,
                stack,
            );
            inline_ancestors.pop();
            continue;
        }
        if let ModuleFileLookup::Found(child_path) = rils_project::resolve_child_module_file(
            parent_file,
            parent_kind,
            inline_ancestors,
            source_roots,
            name,
        ) {
            let child_kind = if child_path.file_name().is_some_and(|f| f == "mod.rils") {
                ParentModuleKind::DirectoryMod
            } else {
                ParentModuleKind::FileMod
            };
            stack.push((child_path, child_kind));
        }
    }
}

pub(crate) fn format_candidates(candidates: &[PathBuf]) -> String {
    match candidates {
        [] => "a matching module file".into(),
        [only] => format!("`{}`", only.display()),
        [first, second] => format!("`{}` or `{}`", first.display(), second.display()),
        many => many
            .iter()
            .map(|p| format!("`{}`", p.display()))
            .collect::<Vec<_>>()
            .join(", "),
    }
}
