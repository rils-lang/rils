//! workspace loading for the analyzer service.
use super::*;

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
        let files = self
            .projects
            .iter()
            .flat_map(project_sources)
            .collect::<HashSet<_>>();
        self.load_sources(files)?;
        self.reanalyze_documents();
        Ok(())
    }

    /// didOpen can arrive outside a workspace folder or after a project was created.
    pub(super) fn discover_document_project(&mut self, uri: &str) -> Result<bool, AnyError> {
        if self.workspace_documents.contains(uri)
            && self
                .documents
                .get(uri)
                .and_then(|doc| self.project_for_source(doc.source_id))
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
        if project.module_for_file(&path).is_none() && project.prelude() != Some(path.as_path()) {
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
            let uri = self.paths().uri(&path).to_owned();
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
    project
        .modules()
        .map(|file| file.path.clone())
        .chain(project.prelude().map(Path::to_path_buf))
}
