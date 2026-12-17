use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use rils_frontend::{
    CompilationSession, FrontendError, ProjectId, SourceId,
    ast::Program,
    lexer,
    macros::{self, NativeMacroDefinition},
    parser::{self, ParseCapabilities},
};
use rils_host::HostContract;
use rils_project::Project;

#[derive(Default)]
pub struct ProjectSources {
    by_path: HashMap<PathBuf, SourceId>,
    session: CompilationSession,
    project: Option<ProjectId>,
    bytecode_builtin_impls_installed: bool,
}

impl ProjectSources {
    pub fn register_project(&mut self, project: &Project) {
        let project_id = self.session.register_project(project.name());
        self.project = Some(project_id);
        for dependency in project.dependencies() {
            if let Some(prelude) = &dependency.prelude {
                let source = self.register_path(prelude);
                self.session
                    .project_mut(project_id)
                    .unwrap()
                    .register_dependency_source(source, &dependency.name);
            }
        }
    }

    fn register_path(&mut self, path: &Path) -> SourceId {
        let key = source_path_key(path);
        if let Some(id) = self.by_path.get(&key) {
            return *id;
        }
        let name = path.to_string_lossy().into_owned();
        let id = self.session.sources_mut().reserve(name);
        self.by_path.insert(key, id);
        id
    }

    pub fn register_source(&mut self, path: &Path, source: &str) -> SourceId {
        let (id, _) = self.sync_source(path, source);
        id
    }

    /// Updates a source file in the underlying `CompilationSession`, returning `(SourceId, changed)`.
    /// Unchanged file text preserves the existing `SourceId`, cached parse tree, and project analyses.
    pub fn sync_source(&mut self, path: &Path, source: &str) -> (SourceId, bool) {
        let id = self.register_path(path);
        let prev_gen = self.session.sources().generation(id);
        let name = self
            .session
            .sources()
            .source_file(id)
            .expect("registered source has metadata")
            .name
            .clone();
        self.session
            .update_source(id, name, source, ParseCapabilities::USER);
        let changed = prev_gen != self.session.sources().generation(id);
        (id, changed)
    }

    /// Synchronizes an explicit `mod`-tree topology with the session, reusing existing `ModuleId`s
    /// and cached analyses when the module graph has not changed. Returns `true` if topology changed.
    pub fn sync_module_topology(
        &mut self,
        project_name: &str,
        desired_modules: &[(&str, SourceId, Option<&str>)],
        desired_dep_preludes: &[(SourceId, &str)],
    ) -> bool {
        let project_id = self.session.register_project(project_name);
        self.project = Some(project_id);

        let previous_entry = self
            .session
            .project(project_id)
            .and_then(|semantics| semantics.entry_source());

        let expected_root_lib = desired_modules
            .iter()
            .any(|(_, _, dep)| *dep == Some(project_name))
            .then_some(project_name);
        let topology_matches = self.session.project(project_id).is_some_and(|existing| {
            if existing.module_graph().root_lib_package() != expected_root_lib {
                return false;
            }
            let mut existing_modules: Vec<(&str, Option<SourceId>)> = existing
                .modules()
                .filter(|m| m.source.is_some())
                .map(|m| (m.path.as_str(), m.source))
                .collect();
            existing_modules.sort_unstable();
            let mut expected_modules: Vec<(&str, Option<SourceId>)> = desired_modules
                .iter()
                .map(|(path, src, _)| (*path, Some(*src)))
                .collect();
            expected_modules.sort_unstable();
            if existing_modules != expected_modules {
                return false;
            }
            let expected_pkgs: HashMap<SourceId, &str> = desired_modules
                .iter()
                .filter_map(|(_, src, pkg)| pkg.map(|p| (*src, p)))
                .chain(desired_dep_preludes.iter().copied())
                .collect();
            let graph = existing.module_graph();
            expected_pkgs.iter().all(|(src, pkg)| {
                graph
                    .module_for_source(*src)
                    .and_then(|m| graph.package_name(m.id))
                    == Some(*pkg)
                    || desired_dep_preludes
                        .iter()
                        .any(|(ps, pp)| ps == src && pp == pkg)
            })
        });

        if topology_matches
            && self
                .session
                .project(project_id)
                .is_some_and(|p| p.modules().len() > 0 || desired_modules.is_empty())
        {
            return false;
        }

        let mut index = rils_frontend::ProjectSemanticIndex::default();
        if let Some(root_lib) = expected_root_lib {
            index.set_root_lib_package(root_lib);
        }
        if let Some(entry) = previous_entry {
            index.set_entry_source(entry);
        }
        for (path, source, dep) in desired_modules {
            index.register(path, *source);
            if let Some(package) = dep {
                index.register_dependency_source(*source, package);
            }
        }
        for (source, package) in desired_dep_preludes {
            index.register_dependency_source(*source, package);
        }
        let mapping = self.session.replace_project(project_id, index);
        if let Some(syntax) = self.session.project_syntax_mut(project_id) {
            let valid_ids: std::collections::HashSet<_> = mapping.values().copied().collect();
            syntax.retain_modules(|id| valid_ids.contains(&id));
        }
        true
    }

    pub fn source_id(&self, path: &Path) -> Option<SourceId> {
        self.by_path.get(&source_path_key(path)).copied()
    }

    pub fn session(&self) -> &CompilationSession {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut CompilationSession {
        &mut self.session
    }

    pub fn clear_roots(&mut self) {
        let project = self.project_id();
        self.bytecode_builtin_impls_installed = false;
        self.session
            .project_syntax_mut(project)
            .expect("registered project has syntax state")
            .clear_roots();
    }

    pub fn clear_scripts(&mut self) {
        let project = self.project_id();
        self.session
            .project_syntax_mut(project)
            .expect("registered project has syntax state")
            .clear_scripts();
    }

    pub fn has_module_program(&self, source: SourceId) -> bool {
        let project = self.project_id();
        let Some(module) = self
            .session
            .project(project)
            .and_then(|semantics| semantics.module(source))
        else {
            return false;
        };
        self.session
            .project_syntax(project)
            .is_some_and(|syntax| syntax.has_module(module.id))
    }

    /// Idempotently installs standard-library bytecode builtin impls into the session's root
    /// program before frontend analysis so `rils_compiler` can skip a redundant second pass.
    pub fn ensure_bytecode_builtin_impls(&mut self) {
        if self.bytecode_builtin_impls_installed {
            return;
        }
        let project = self.project_id();
        let syntax = self
            .session
            .project_syntax_mut(project)
            .expect("registered project has syntax state");
        if syntax.roots().len() == 0 {
            syntax.push_root(Program {
                statements: Vec::new(),
                language_declaration_spans: Vec::new(),
                type_references: Vec::new(),
                macros: Vec::new(),
                generated_sources: Vec::new(),
            });
        }
        if let Some(root) = syntax.roots_mut().next() {
            rils_frontend::append_bytecode_builtin_impls(root, SourceId::UNKNOWN);
        }
        self.bytecode_builtin_impls_installed = true;
    }

    pub fn has_bytecode_builtin_impls(&self) -> bool {
        self.bytecode_builtin_impls_installed
    }

    pub fn project_id(&self) -> ProjectId {
        self.project
            .expect("project sources must register a project before use")
    }

    pub fn set_entry_source(&mut self, source: SourceId) {
        let project = self.project_id();
        if self
            .session
            .project(project)
            .and_then(|semantics| semantics.entry_source())
            == Some(source)
        {
            return;
        }
        self.session
            .project_mut(project)
            .expect("registered project has semantic state")
            .set_entry_source(source);
    }

    pub fn has_roots(&self) -> bool {
        let project = self.project_id();
        self.session
            .project_syntax(project)
            .is_some_and(|syntax| syntax.roots().len() > 0)
    }

    pub fn push_root_program(&mut self, program: Program) {
        let project = self.project_id();
        self.session
            .project_syntax_mut(project)
            .expect("registered project has syntax state")
            .push_root(program);
    }

    pub fn mark_script(&mut self, module_path: &str, path: &Path) {
        let project = self.project_id();
        self.session
            .project_syntax_mut(project)
            .expect("registered project")
            .mark_script(module_path, path.to_string_lossy().into_owned());
    }

    pub fn set_module_program(&mut self, source: SourceId, program: Program) {
        let project = self.project_id();
        let module = self
            .session
            .project(project)
            .and_then(|semantics| semantics.module(source))
            .expect("registered project source has a module identity")
            .id;
        self.session
            .project_syntax_mut(project)
            .expect("registered project has syntax state")
            .insert_module(module, program);
    }

    pub fn analyze_project(&mut self, host: &HostContract) {
        let project = self.project_id();
        self.session
            .analyze_project_cached(project, host)
            .expect("registered project analysis");
    }

    pub fn prepared_root_program(&mut self) -> Program {
        let project = self.project_id();
        self.session.prepare_project(project);
        self.session
            .project_syntax(project)
            .expect("registered project syntax")
            .root_program()
    }

    pub fn parse(
        &self,
        id: SourceId,
        native_macros: &[NativeMacroDefinition],
    ) -> Result<Program, FrontendError> {
        if native_macros == macros::STANDARD_NATIVE_MACROS {
            return self.session.sources().parse(id);
        }
        let source = self
            .session
            .sources()
            .source_text(id)
            .expect("source must be registered before parsing");
        let tokens = lexer::lex_with_source_id(source, id).map_err(FrontendError::Lex)?;
        parser::parse_with_native_macros(tokens, native_macros).map_err(FrontendError::Parse)
    }

    pub fn location(&self, id: SourceId) -> Option<(&str, &str)> {
        let file = self.session.sources().source_file(id)?;
        let source = self.session.sources().source_text(id)?;
        Some((&file.name, source))
    }
}

pub(crate) fn source_path_key(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(current) = std::env::current_dir() {
        current.join(path)
    } else {
        path.to_path_buf()
    };
    normalize_path(&absolute)
}

fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                normalized.push(component.as_os_str());
            }
        }
    }
    normalized
}
