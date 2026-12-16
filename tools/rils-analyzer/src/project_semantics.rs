//! project semantics for the analyzer service.
use super::*;

impl Server {
    pub(super) fn projects_affected_by_source(&self, source: SourceId) -> Option<HashSet<PathBuf>> {
        let uri = &self.compilation.sources().source_file(source)?.name;
        let mut affected = HashSet::new();
        if let Some(path) = file_uri_to_path(uri) {
            for project in &self.projects {
                if project.contains_source_file(&path) {
                    affected.insert(project.root().to_path_buf());
                }
            }
        }
        if affected.is_empty()
            && let Some(owner) = self.project_for_source(source)
        {
            affected.insert(owner.root().to_path_buf());
        }
        (!affected.is_empty()).then_some(affected)
    }

    pub(super) fn reanalyze_documents(&mut self) {
        self.reanalyze_selected_projects(None);
    }

    pub(super) fn reanalyze_selected_projects(&mut self, selected: Option<&HashSet<PathBuf>>) {
        for (uri, document) in &self.documents {
            if selected.is_some_and(|selected| {
                !self
                    .project_for_source(document.source_id)
                    .is_some_and(|project| selected.contains(project.root()))
            }) {
                continue;
            }
            let capabilities = self
                .compilation
                .sources()
                .parse_capabilities(document.source_id)
                .unwrap_or_else(|| self.paths().capabilities(uri));
            self.compilation.update_source(
                document.source_id,
                uri.clone(),
                document.text.clone(),
                capabilities,
            );
        }
        let mod_meta = self.rebuild_project_semantics(selected);
        let analyses = self
            .documents
            .values()
            .filter(|document| {
                selected.is_none_or(|selected| {
                    self.project_for_source(document.source_id)
                        .is_some_and(|project| selected.contains(project.root()))
                })
            })
            .map(|document| {
                (
                    document.source_id,
                    self.analyze_source(document.source_id, None),
                )
            })
            .collect::<HashMap<_, _>>();
        for document in self.documents.values_mut() {
            if let Some(analysis) = analyses.get(&document.source_id) {
                let mut analysis = analysis.clone();
                let mut editor = server_state::EditorCache::default();
                if let Some(meta) = mod_meta.get(&document.source_id) {
                    editor.mod_targets = meta.mod_targets.clone();
                    if !meta.diagnostics.is_empty()
                        && let Ok(doc_analysis) = &mut analysis
                    {
                        let mut merged = (**doc_analysis).clone();
                        merged.diagnostics.extend(meta.diagnostics.iter().cloned());
                        merged
                            .diagnostics
                            .sort_by_key(|d| (d.span.start, d.span.end));
                        *doc_analysis = Arc::new(merged);
                    }
                }
                document.analysis = analysis;
                document.editor = editor;
            }
        }
    }

    pub(super) fn rebuild_project_semantics(
        &mut self,
        selected: Option<&HashSet<PathBuf>>,
    ) -> HashMap<SourceId, mod_tree::SourceModTreeMeta> {
        if selected.is_none() {
            self.compilation.clear_projects();
        }
        for project in &self.projects {
            self.compilation
                .register_project(project_session_name(project));
        }
        let mut all_meta: HashMap<SourceId, mod_tree::SourceModTreeMeta> = HashMap::new();
        for project_idx in 0..self.projects.len() {
            let project = self.projects[project_idx].clone();
            if selected.is_some_and(|selected| !selected.contains(project.root())) {
                continue;
            }
            let project_id = self
                .compilation
                .register_project(project_session_name(&project));
            let built = self.build_project_mod_tree(&project);
            for (source_id, meta) in built.meta {
                let is_owner = self
                    .project_for_source(source_id)
                    .is_some_and(|owner| owner.root() == project.root());
                if is_owner || !all_meta.contains_key(&source_id) {
                    all_meta.insert(source_id, meta);
                }
            }
            let module_ids = self.compilation.replace_project(project_id, built.index);
            let syntax = self
                .compilation
                .project_syntax_mut(project_id)
                .expect("registered project must have syntax storage");
            *syntax = Default::default();
            for program in built.roots {
                syntax.push_root(program);
            }
            for (module, module_path, file_display, source, program) in built.scripts {
                syntax.insert_script_file(
                    module_ids[&module],
                    &module_path,
                    file_display,
                    source,
                    program,
                );
            }
            for (module, program) in built.modules {
                syntax.insert_module(module_ids[&module], program);
            }
            self.compilation.prepare_project(project_id);
        }
        // Topology is installed first; dependencies are analyzed before consumers.
        let mut pending = self
            .projects
            .iter()
            .filter(|project| selected.is_none_or(|selected| selected.contains(project.root())))
            .collect::<Vec<_>>();
        while !pending.is_empty() {
            let ready = pending.iter().position(|project| {
                let id = self
                    .compilation
                    .project_id(&project_session_name(project))
                    .unwrap();
                self.compilation
                    .project(id)
                    .unwrap()
                    .dependencies()
                    .all(|dependency| {
                        !pending.iter().any(|candidate| {
                            self.compilation
                                .project_id(&project_session_name(candidate))
                                == Some(dependency)
                        })
                    })
            });
            let Some(ready) = ready else {
                let _ = self.show_workspace_error("cyclic project analysis dependencies".into());
                break;
            };
            let project = pending.remove(ready);
            let id = self
                .compilation
                .project_id(&project_session_name(project))
                .unwrap();
            let host = self.host_for_project(project).clone();
            if let Err(error) = self.compilation.analyze_project_cached(id, &host) {
                let _ = self.show_workspace_error(error.to_string());
            }
        }
        all_meta
    }

    pub(super) fn project_semantics(&self, project: &Project) -> Option<&ProjectSemanticIndex> {
        self.compilation
            .project_id(&project_session_name(project))
            .and_then(|id| self.compilation.project(id))
    }

    pub(super) fn project_analysis(&self, project: &Project) -> Option<&DocumentAnalysis> {
        self.compilation
            .project_id(&project_session_name(project))
            .and_then(|id| {
                self.compilation
                    .project_analysis(id, self.host_for_project(project))
            })
    }

    pub(super) fn document_uri_for_source(&self, source: SourceId) -> Option<&str> {
        self.documents
            .iter()
            .find(|(_, document)| document.source_id == source)
            .map(|(uri, _)| uri.as_str())
    }

    pub(super) fn project_definition_by_id(
        &self,
        id: rils_frontend::DefId,
    ) -> Option<&DefinitionData> {
        if let Some(definition) = self.projects.iter().find_map(|project| {
            self.project_analysis(project)
                .and_then(|analysis| analysis.def_map.definition(id))
        }) {
            return Some(definition);
        }
        self.compilation
            .projects()
            .find_map(|index| index.definition(id))
    }
}
