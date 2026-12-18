//! workspace loading for the analyzer service.
use super::*;

const EAGER_WORKSPACE_PROJECT_LIMIT: usize = 8;
const EAGER_WORKSPACE_FILE_LIMIT: usize = 128;

pub(super) fn is_loose_legacy_project(project: &Project) -> bool {
    project.manifest_path().is_none() && !project.has_lib() && !project.has_bin()
}

impl Server {
    pub(super) fn load_projects(&mut self, initialization: &Value) -> Result<(), AnyError> {
        let mut seen = HashSet::new();
        self.projects.clear();
        self.project_paths.take();
        for root in workspace_roots(initialization) {
            match workspace::discover_workspace_projects(&root) {
                Ok(load) => {
                    for error in load.errors {
                        self.show_workspace_error(error)?;
                    }
                    self.projects.extend(
                        load.projects
                            .into_iter()
                            .filter(|project| seen.insert(project.root().to_path_buf())),
                    );
                }
                Err(error) => self.show_workspace_error(format!(
                    "failed to load workspace `{}`: {error}",
                    root.display()
                ))?,
            }
        }
        self.compilation.clear_projects();
        Ok(())
    }

    pub(super) fn show_workspace_error(&self, message: String) -> Result<(), AnyError> {
        self.connection
            .sender
            .send(Message::Notification(Notification::new(
                "window/showMessage".to_owned(),
                json!({"type": 1, "message": message}),
            )))?;
        Ok(())
    }

    pub(super) fn load_workspace(&mut self) -> Result<(), AnyError> {
        let structured_indices: Vec<usize> = self
            .projects
            .iter()
            .enumerate()
            .filter(|(_, project)| !is_loose_legacy_project(project))
            .map(|(index, _)| index)
            .collect();
        let total_files: usize = self
            .projects
            .iter()
            .map(|project| project.source_files().len())
            .sum();

        // Large multi-project repositories (e.g. a workspace root with dozens of nested
        // `rils.toml` projects and hundreds of test fixtures) load and analyze each project
        // lazily on `didOpen` so startup stays responsive instead of freezing for seconds.
        if structured_indices.len() > EAGER_WORKSPACE_PROJECT_LIMIT
            || total_files > EAGER_WORKSPACE_FILE_LIMIT
        {
            return Ok(());
        }

        let files: HashSet<PathBuf> = self.projects.iter().flat_map(project_sources).collect();
        self.load_sources(files)?;

        if !structured_indices.is_empty() {
            let selected: HashSet<PathBuf> = structured_indices
                .iter()
                .map(|&index| self.projects[index].root().to_path_buf())
                .collect();
            self.reanalyze_selected_projects(Some(&selected));
        }

        // Analyze any loose standalone files individually (never coupled into one legacy project).
        let loose_docs: Vec<(String, SourceId)> = self
            .documents
            .iter()
            .filter(|(_, doc)| {
                self.project_for_source(doc.source_id)
                    .is_none_or(is_loose_legacy_project)
            })
            .map(|(uri, doc)| (uri.clone(), doc.source_id))
            .collect();
        for (uri, source_id) in loose_docs {
            let analysis = self.analyze_source(source_id, Some(&HashMap::new()));
            let mod_targets = self.standalone_mod_targets(&uri, source_id);
            if let Some(doc) = self.documents.get_mut(&uri) {
                doc.analysis = analysis;
                doc.editor.mod_targets = mod_targets;
            }
        }
        Ok(())
    }

    /// Lazily loads source files for an already-discovered structured project when a file inside
    /// it is opened for the first time.
    pub(super) fn ensure_project_loaded_for_uri(&mut self, uri: &str) -> Result<bool, AnyError> {
        let Some(index) = self.paths().owner(uri) else {
            return Ok(false);
        };
        let project = self.projects[index].clone();
        if is_loose_legacy_project(&project) || self.is_project_loaded(&project) {
            return Ok(false);
        }
        let files = project_sources(&project).collect::<Vec<_>>();
        self.load_sources(files)?;
        Ok(true)
    }

    /// didOpen can arrive outside a workspace folder or after a project was created.
    pub(super) fn discover_document_project(&mut self, uri: &str) -> Result<bool, AnyError> {
        if self
            .paths()
            .owner(uri)
            .and_then(|index| self.projects.get(index))
            .is_some_and(|project| project.manifest_path().is_some())
        {
            return Ok(false);
        }
        let Some(path) = file_uri_to_path(uri).filter(|path| path.is_file()) else {
            return Ok(false);
        };
        let Some(project) = Project::discover_configured(&path, None)? else {
            return Ok(false);
        };
        if !project.contains_source_file(&path) {
            return Ok(false);
        }
        let root_uri = path_to_file_uri(project.root());
        let existing = self
            .projects
            .iter()
            .position(|p| path_to_file_uri(p.root()) == root_uri);
        let files = project_sources(&project).collect::<Vec<_>>();
        let id = self
            .compilation
            .register_project(project_session_name(&project));
        for error in self.hosts.refresh_project(id, &project, existing.is_some()) {
            self.show_workspace_error(error)?;
        }
        if let Some(index) = existing {
            self.projects[index] = project;
        } else {
            // A configured project owns its modules even if a legacy root also scanned them.
            let index = self
                .projects
                .iter()
                .position(|p| p.manifest_path().is_none())
                .unwrap_or(self.projects.len());
            self.projects.insert(index, project);
        }
        self.project_paths.take();
        self.load_sources(files)?;
        Ok(true)
    }

    fn load_sources(&mut self, files: impl IntoIterator<Item = PathBuf>) -> Result<(), AnyError> {
        for path in files {
            let uri = self.paths().uri(&path);
            if self.documents.contains_key(&uri) {
                self.workspace_documents.insert(uri);
                continue;
            }
            let text = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) => {
                    self.show_workspace_error(format!(
                        "failed to read source `{}`: {error}",
                        path.display()
                    ))?;
                    continue;
                }
            };
            let source_id = match self.source_id_for_uri(&uri) {
                Ok(source_id) => source_id,
                Err(error) => {
                    self.show_workspace_error(error.to_string())?;
                    break;
                }
            };
            let capabilities = self.paths().capabilities(&uri);
            self.compilation
                .update_source(source_id, uri.clone(), text.clone(), capabilities);
            self.workspace_documents.insert(uri.clone());
            self.documents
                .insert(uri, Document::pending(source_id, text));
        }
        Ok(())
    }
}

fn project_sources(project: &Project) -> impl Iterator<Item = PathBuf> + '_ {
    project.all_source_files().map(Path::to_path_buf)
}
