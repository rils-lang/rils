//! Live explicit `mod` tree discovery for the analyzer service.
//! Mirrors `rils_driver::mod_tree` while reading unsaved in-memory ASTs from
//! `CompilationSession` and recording per-file diagnostics and `mod` navigation targets.

use super::*;
use rils_frontend::{
    ModuleId,
    analysis::AnalysisDiagnostic,
    ast::Program,
    source_file::{self, FileKind},
};
use rils_project::{ModuleFileLookup, ParentModuleKind, ProjectOrigin};

#[derive(Default)]
pub(super) struct SourceModTreeMeta {
    pub(super) diagnostics: Vec<AnalysisDiagnostic>,
    pub(super) mod_targets: HashMap<Span, String>,
}

pub(super) struct BuiltProjectModTree {
    pub(super) index: ProjectSemanticIndex,
    pub(super) roots: Vec<Program>,
    pub(super) modules: Vec<(ModuleId, Program)>,
    pub(super) scripts: Vec<(ModuleId, String, String, SourceId, Program)>,
    pub(super) meta: HashMap<SourceId, SourceModTreeMeta>,
}

impl Server {
    /// Resolve external `mod foo;` navigation targets for a single standalone/loose file without
    /// scanning or reanalyzing sibling files across a legacy workspace root.
    pub(super) fn standalone_mod_targets(
        &self,
        uri: &str,
        source_id: SourceId,
    ) -> HashMap<Span, String> {
        let mut targets = HashMap::new();
        let Some(path) = file_uri_to_path(uri) else {
            return targets;
        };
        let Ok(program) = self.parse_source(source_id) else {
            return targets;
        };
        if !has_external_mod_declaration(&program.statements) {
            return targets;
        }
        let parent_dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let source_roots = vec![parent_dir];
        let mut inline_ancestors = Vec::new();
        self.collect_direct_mod_targets(
            &program.statements,
            &path,
            ParentModuleKind::CrateRoot,
            &mut inline_ancestors,
            &source_roots,
            &mut targets,
        );
        targets
    }

    fn collect_direct_mod_targets(
        &self,
        statements: &[Stmt],
        parent_file: &Path,
        parent_kind: ParentModuleKind,
        inline_ancestors: &mut Vec<String>,
        source_roots: &[PathBuf],
        targets: &mut HashMap<Span, String>,
    ) {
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
            if let Some(children) = statements {
                inline_ancestors.push(name.clone());
                self.collect_direct_mod_targets(
                    children,
                    parent_file,
                    parent_kind,
                    inline_ancestors,
                    source_roots,
                    targets,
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
                targets.insert(*name_span, self.paths().uri(&child_path));
            }
        }
    }

    pub(super) fn build_project_mod_tree(&mut self, project: &Project) -> BuiltProjectModTree {
        let mut builder = AnalyzerTreeBuilder {
            server: self,
            project,
            index: ProjectSemanticIndex::default(),
            roots: Vec::new(),
            modules: Vec::new(),
            scripts: Vec::new(),
            seen_uris: HashSet::new(),
            meta: HashMap::new(),
        };
        builder.build();
        BuiltProjectModTree {
            index: builder.index,
            roots: builder.roots,
            modules: builder.modules,
            scripts: builder.scripts,
            meta: builder.meta,
        }
    }
}

struct AnalyzerTreeBuilder<'a> {
    server: &'a mut Server,
    project: &'a Project,
    index: ProjectSemanticIndex,
    roots: Vec<Program>,
    modules: Vec<(ModuleId, Program)>,
    scripts: Vec<(ModuleId, String, String, SourceId, Program)>,
    seen_uris: HashSet<String>,
    meta: HashMap<SourceId, SourceModTreeMeta>,
}

impl AnalyzerTreeBuilder<'_> {
    fn build(&mut self) {
        // 1. Direct dependencies: load each dependency's prelude (if any) and library root.
        let dependencies = self.project.dependencies().cloned().collect::<Vec<_>>();
        for dependency in &dependencies {
            if let Some(prelude_path) = &dependency.prelude
                && let Some((source_id, program)) = self.load_document_ast(prelude_path)
            {
                self.index
                    .register_dependency_source(source_id, &dependency.name);
                self.forbid_external_mods_in_prelude(source_id, &program.statements);
                self.roots.push(program);
            }
            let mut loading = HashSet::new();
            self.expand_root_file(
                &dependency.lib_root,
                vec![dependency.name.clone()],
                Some(dependency.name.clone()),
                &dependency.source_roots,
                false,
                false,
                &mut loading,
            );
        }

        // 2. Project's own prelude (if any).
        if let Some(prelude_path) = self.project.prelude().map(Path::to_path_buf)
            && let Some((source_id, program)) = self.load_document_ast(&prelude_path)
        {
            self.index.set_entry_source(source_id);
            self.forbid_external_mods_in_prelude(source_id, &program.statements);
            self.roots.push(program);
        }

        // 3. Project's own crate roots (`lib.rils` and/or `main.rils`).
        let allow_reserved = matches!(self.project.origin(), ProjectOrigin::Language(_));
        let source_roots = self.project.source_roots().to_vec();
        let lib_root = self.project.lib_root().map(Path::to_path_buf);
        let bin_root = self.project.bin_root().map(Path::to_path_buf);
        let project_name = self.project.name().to_owned();

        let has_explicit_root = lib_root.is_some() || bin_root.is_some();
        match (lib_root, bin_root) {
            (Some(lib_path), Some(bin_path)) => {
                // Dual-target project: mount own `lib.rils` under `<project.name>` and
                // `main.rils` at root `""`, matching `rils_driver` and Cargo semantics.
                self.index.set_root_lib_package(&project_name);
                let mut lib_loading = HashSet::new();
                self.expand_root_file(
                    &lib_path,
                    vec![project_name.clone()],
                    Some(project_name),
                    &source_roots,
                    allow_reserved,
                    false,
                    &mut lib_loading,
                );
                let mut bin_loading = HashSet::new();
                self.expand_root_file(
                    &bin_path,
                    Vec::new(),
                    None,
                    &source_roots,
                    allow_reserved,
                    true,
                    &mut bin_loading,
                );
            }
            (Some(lib_path), None) => {
                let mut loading = HashSet::new();
                self.expand_root_file(
                    &lib_path,
                    Vec::new(),
                    None,
                    &source_roots,
                    allow_reserved,
                    false,
                    &mut loading,
                );
            }
            (None, Some(bin_path)) => {
                let mut loading = HashSet::new();
                self.expand_root_file(
                    &bin_path,
                    Vec::new(),
                    None,
                    &source_roots,
                    allow_reserved,
                    true,
                    &mut loading,
                );
            }
            (None, None) => {
                // Legacy folder or script-only project without `lib.rils`/`main.rils`.
                // If any standalone file declares external `mod foo;`, resolve its
                // navigation targets so Go to Definition still works.
                let own_files = self.project.source_files().to_vec();
                for path in &own_files {
                    let uri = self.server.paths().uri(path);
                    let Some((source_id, program)) = self.load_document_ast(path) else {
                        continue;
                    };
                    if has_external_mod_declaration(&program.statements) {
                        let mut loading = HashSet::from([uri.clone()]);
                        self.record_standalone_mod_targets(
                            source_id,
                            &program.statements,
                            path,
                            ParentModuleKind::CrateRoot,
                            &mut Vec::new(),
                            &source_roots,
                            &mut loading,
                        );
                    }
                }
            }
        }

        // 4. Warn on unlinked non-script source files when the project has an explicit root.
        if has_explicit_root {
            let prelude_uri = self.project.prelude().map(|p| self.server.paths().uri(p));
            for path in self.project.source_files() {
                let uri = self.server.paths().uri(path);
                if self.seen_uris.contains(&uri) || prelude_uri.as_deref() == Some(uri.as_str()) {
                    continue;
                }
                let Some(document) = self.server.documents.get(&uri) else {
                    continue;
                };
                let source_id = document.source_id;
                let is_script = self
                    .server
                    .parse_source(source_id)
                    .ok()
                    .or_else(|| {
                        self.server
                            .compilation
                            .sources()
                            .last_valid_parse(source_id)
                    })
                    .is_some_and(|program| source_file::kind(&program) == FileKind::Script);
                if is_script {
                    continue;
                }
                let suggestion = suggested_module_name(path)
                    .map(|name| format!("; declare `mod {name};` in its parent module"))
                    .unwrap_or_default();
                self.push_diagnostic(
                    source_id,
                    DiagnosticSeverity::Warning,
                    format!("file is not included in the module tree{suggestion}"),
                    Span::in_source(source_id, 0, 0),
                );
            }
        }
    }

    fn load_document_ast(&mut self, path: &Path) -> Option<(SourceId, Program)> {
        let uri = self.server.paths().uri(path);
        let source_id = if let Some(document) = self.server.documents.get(&uri) {
            document.source_id
        } else {
            let text = fs::read_to_string(path).ok()?;
            let source_id = self.server.source_id_for_uri(&uri).ok()?;
            let capabilities = self.server.paths().capabilities(&uri);
            self.server.compilation.update_source(
                source_id,
                uri.clone(),
                text.clone(),
                capabilities,
            );
            self.server.workspace_documents.insert(uri.clone());
            self.server
                .documents
                .insert(uri, Document::pending(source_id, text));
            source_id
        };
        let program = self.server.parse_source(source_id).ok().or_else(|| {
            self.server
                .compilation
                .sources()
                .last_valid_parse(source_id)
        })?;
        Some((source_id, program))
    }

    fn push_diagnostic(
        &mut self,
        source_id: SourceId,
        severity: DiagnosticSeverity,
        message: String,
        span: Span,
    ) {
        self.meta
            .entry(source_id)
            .or_default()
            .diagnostics
            .push(AnalysisDiagnostic {
                severity,
                message,
                span,
            });
    }

    fn record_mod_target(&mut self, source_id: SourceId, name_span: Span, target_uri: String) {
        self.meta
            .entry(source_id)
            .or_default()
            .mod_targets
            .insert(name_span, target_uri);
    }

    fn forbid_external_mods_in_prelude(&mut self, source_id: SourceId, statements: &[Stmt]) {
        for statement in statements {
            if let Stmt::Module {
                name,
                name_span,
                statements,
                ..
            } = statement
            {
                if let Some(children) = statements {
                    self.forbid_external_mods_in_prelude(source_id, children);
                } else {
                    self.push_diagnostic(
                        source_id,
                        DiagnosticSeverity::Error,
                        format!("external module declaration `mod {name};` is not allowed in `prelude.rils`"),
                        *name_span,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_root_file(
        &mut self,
        file_path: &Path,
        module_prefix: Vec<String>,
        package: Option<String>,
        source_roots: &[PathBuf],
        allow_reserved: bool,
        allow_script: bool,
        loading: &mut HashSet<String>,
    ) {
        let uri = self.server.paths().uri(file_path);
        if !self.seen_uris.insert(uri.clone()) {
            return;
        }
        let Some((source_id, program)) = self.load_document_ast(file_path) else {
            return;
        };
        let module_path = module_prefix.join("::");
        let module_id = self.index.register(&module_path, source_id);
        if let Some(package_name) = &package {
            self.index
                .register_dependency_source(source_id, package_name);
        }
        if !allow_script && source_file::kind(&program) == FileKind::Script {
            self.scripts.push((
                module_id,
                module_path,
                file_path.display().to_string(),
                source_id,
                program,
            ));
            return;
        }
        loading.insert(uri.clone());
        let statements = program.statements.clone();
        self.modules.push((module_id, program));
        let mut prefix = module_prefix;
        let mut inline_ancestors = Vec::new();
        self.visit_mod_declarations(
            source_id,
            &statements,
            file_path,
            ParentModuleKind::CrateRoot,
            &mut prefix,
            &mut inline_ancestors,
            package.as_deref(),
            source_roots,
            allow_reserved,
            loading,
        );
        loading.remove(&uri);
    }

    #[allow(clippy::too_many_arguments)]
    fn visit_mod_declarations(
        &mut self,
        parent_source: SourceId,
        statements: &[Stmt],
        parent_file: &Path,
        parent_kind: ParentModuleKind,
        module_prefix: &mut Vec<String>,
        inline_ancestors: &mut Vec<String>,
        package: Option<&str>,
        source_roots: &[PathBuf],
        allow_reserved: bool,
        loading: &mut HashSet<String>,
    ) {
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
                self.push_diagnostic(
                    parent_source,
                    DiagnosticSeverity::Error,
                    format!("invalid module name `{name}`"),
                    *name_span,
                );
                continue;
            }
            if package.is_none()
                && module_prefix.is_empty()
                && (self.project.dependency(name).is_some()
                    || (self.project.has_lib()
                        && self.project.has_bin()
                        && self.project.name() == name))
            {
                // `rils_frontend` reports the module/dependency conflict diagnostic;
                // skip loading so it does not overwrite the mounted package root.
                continue;
            }
            if let Some(children) = statements {
                module_prefix.push(name.clone());
                inline_ancestors.push(name.clone());
                self.visit_mod_declarations(
                    parent_source,
                    children,
                    parent_file,
                    parent_kind,
                    module_prefix,
                    inline_ancestors,
                    package,
                    source_roots,
                    allow_reserved,
                    loading,
                );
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
                    self.push_diagnostic(
                        parent_source,
                        DiagnosticSeverity::Error,
                        format!(
                            "cannot find module `{name}`; expected {}",
                            format_candidates(&candidates)
                        ),
                        *name_span,
                    );
                    continue;
                }
                ModuleFileLookup::Ambiguous { candidates } => {
                    self.push_diagnostic(
                        parent_source,
                        DiagnosticSeverity::Error,
                        format!(
                            "module `{name}` is provided by both {}",
                            format_candidates(&candidates)
                        ),
                        *name_span,
                    );
                    continue;
                }
            };
            let child_uri = self.server.paths().uri(&child_path);
            self.record_mod_target(parent_source, *name_span, child_uri.clone());

            if !loading.insert(child_uri.clone()) {
                self.push_diagnostic(
                    parent_source,
                    DiagnosticSeverity::Error,
                    format!("cyclic module load detected at `{}`", child_path.display()),
                    *name_span,
                );
                continue;
            }
            if !self.seen_uris.insert(child_uri.clone()) {
                loading.remove(&child_uri);
                self.push_diagnostic(
                    parent_source,
                    DiagnosticSeverity::Error,
                    format!(
                        "module file `{}` is declared more than once",
                        child_path.display()
                    ),
                    *name_span,
                );
                continue;
            }
            let Some((child_source, program)) = self.load_document_ast(&child_path) else {
                loading.remove(&child_uri);
                continue;
            };
            module_prefix.push(name.clone());
            let child_module_path = module_prefix.join("::");
            let module_id = self.index.register(&child_module_path, child_source);
            if let Some(package_name) = package {
                self.index
                    .register_dependency_source(child_source, package_name);
            }
            if source_file::kind(&program) == FileKind::Script {
                self.push_diagnostic(
                    parent_source,
                    DiagnosticSeverity::Error,
                    format!(
                        "cannot import script `{}` as a module",
                        child_path.display()
                    ),
                    *name_span,
                );
                self.scripts.push((
                    module_id,
                    child_module_path,
                    child_path.display().to_string(),
                    child_source,
                    program,
                ));
                module_prefix.pop();
                loading.remove(&child_uri);
                continue;
            }
            let child_kind = if child_path.file_name().is_some_and(|f| f == "mod.rils") {
                ParentModuleKind::DirectoryMod
            } else {
                ParentModuleKind::FileMod
            };
            let child_statements = program.statements.clone();
            self.modules.push((module_id, program));
            let mut child_inline = Vec::new();
            self.visit_mod_declarations(
                child_source,
                &child_statements,
                &child_path,
                child_kind,
                module_prefix,
                &mut child_inline,
                package,
                source_roots,
                allow_reserved,
                loading,
            );
            module_prefix.pop();
            loading.remove(&child_uri);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_standalone_mod_targets(
        &mut self,
        parent_source: SourceId,
        statements: &[Stmt],
        parent_file: &Path,
        parent_kind: ParentModuleKind,
        inline_ancestors: &mut Vec<String>,
        source_roots: &[PathBuf],
        loading: &mut HashSet<String>,
    ) {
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
            if let Some(children) = statements {
                inline_ancestors.push(name.clone());
                self.record_standalone_mod_targets(
                    parent_source,
                    children,
                    parent_file,
                    parent_kind,
                    inline_ancestors,
                    source_roots,
                    loading,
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
                let child_uri = self.server.paths().uri(&child_path);
                self.record_mod_target(parent_source, *name_span, child_uri.clone());
                if loading.insert(child_uri.clone()) {
                    if let Some((child_source, program)) = self.load_document_ast(&child_path) {
                        let child_kind = if child_path.file_name().is_some_and(|f| f == "mod.rils")
                        {
                            ParentModuleKind::DirectoryMod
                        } else {
                            ParentModuleKind::FileMod
                        };
                        let mut child_inline = Vec::new();
                        self.record_standalone_mod_targets(
                            child_source,
                            &program.statements,
                            &child_path,
                            child_kind,
                            &mut child_inline,
                            source_roots,
                            loading,
                        );
                    }
                    loading.remove(&child_uri);
                }
            }
        }
    }
}

fn has_external_mod_declaration(statements: &[Stmt]) -> bool {
    statements.iter().any(|stmt| match stmt {
        Stmt::Module {
            statements: None, ..
        } => true,
        Stmt::Module {
            statements: Some(children),
            ..
        } => has_external_mod_declaration(children),
        _ => false,
    })
}

fn suggested_module_name(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    if stem == "mod" {
        path.parent()?.file_name()?.to_str().map(str::to_owned)
    } else {
        Some(stem.to_owned())
    }
}

fn format_candidates(candidates: &[PathBuf]) -> String {
    candidates
        .iter()
        .map(|path| format!("`{}`", path.display()))
        .collect::<Vec<_>>()
        .join(" or ")
}
