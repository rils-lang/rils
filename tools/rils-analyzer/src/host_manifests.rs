//! Project-scoped manifest loading and transactional refresh.
use super::*;
mod reader;
use reader::read_manifests;

impl Server {
    pub(super) fn load_host_manifests(&mut self, initialization: &Value) -> Result<(), AnyError> {
        self.hosts = HostContexts::default();
        if let Some(options) = initialization.get("initializationOptions")
            && let Err(error) = self.configure_host_manifests(options)
        {
            self.show_workspace_error(error.to_string())?;
        }
        for error in self.refresh_host_manifests(false) {
            self.show_workspace_error(error)?;
        }
        Ok(())
    }

    pub(super) fn reload_host_manifests(&mut self, params: &Value) -> Result<(), AnyError> {
        if params.get("hostManifestPaths").is_none() && params.get("hostManifestProjects").is_none()
        {
            return Err(invalid_data(
                "expected hostManifestPaths or hostManifestProjects",
            ));
        }
        self.configure_host_manifests(params)?;
        let errors = self.refresh_host_manifests(true);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(invalid_data(errors.join("\n")))
        }
    }

    fn configure_host_manifests(&mut self, params: &Value) -> Result<(), AnyError> {
        let loose = params
            .get("hostManifestPaths")
            .map(|_| manifest_paths(params))
            .transpose()?;
        let overrides = params
            .get("hostManifestProjects")
            .map(|projects| {
                let projects = projects
                    .as_array()
                    .ok_or_else(|| invalid_data("hostManifestProjects must be an array"))?;
                let mut result = HashMap::new();
                for project in projects {
                    let uri = string_at(project, &["projectUri"])?;
                    let path = file_uri_to_path(&uri)
                        .ok_or_else(|| invalid_data("projectUri must be a file URI"))?;
                    let uri = path_to_file_uri(&path);
                    if !self
                        .projects
                        .iter()
                        .any(|project| path_to_file_uri(project.root()) == uri)
                    {
                        return Err(invalid_data(format!(
                            "unknown host manifest project `{uri}`"
                        )));
                    }
                    if result
                        .insert(uri.clone(), manifest_paths(project)?)
                        .is_some()
                    {
                        return Err(invalid_data(format!(
                            "duplicate host manifest project `{uri}`"
                        )));
                    }
                }
                Ok::<_, AnyError>(result)
            })
            .transpose()?;
        // Validate the complete configuration before changing any selection.
        if let Some(paths) = loose {
            self.hosts.loose_paths = paths;
        }
        if let Some(overrides) = overrides {
            self.hosts.overrides = overrides;
        }
        Ok(())
    }

    fn refresh_host_manifests(&mut self, transactional: bool) -> Vec<String> {
        let (contract, mut errors) = read_manifests(self.hosts.loose_paths.clone());
        if !transactional || errors.is_empty() {
            self.hosts.loose = contract;
        }
        for project in &self.projects {
            if transactional
                && !self.is_project_loaded(project)
                && !self
                    .hosts
                    .overrides
                    .contains_key(&path_to_file_uri(project.root()))
            {
                continue;
            }
            let id = self
                .compilation
                .register_project(project_session_name(project));
            errors.extend(self.hosts.refresh_project(id, project, transactional));
        }
        errors
    }
}

impl HostContexts {
    pub(super) fn refresh_project(
        &mut self,
        id: rils_frontend::ProjectId,
        project: &Project,
        transactional: bool,
    ) -> Vec<String> {
        let paths = if let Some(paths) = self.overrides.get(&path_to_file_uri(project.root())) {
            Ok(paths.clone())
        } else if !transactional {
            Ok(project.host_manifests().to_vec())
        } else {
            // Rediscover files and configured directories on every refresh,
            // including additions, removals and edits to the project's config.
            project
                .manifest_path()
                .map_or_else(
                    || Project::for_legacy_entry(project.root()),
                    Project::from_file,
                )
                .map(|fresh| fresh.host_manifests().to_vec())
        };
        let (contract, project_errors) = match paths {
            Ok(paths) => read_manifests(paths),
            Err(error) => (HostContract::new(), vec![error.to_string()]),
        };
        if !transactional || project_errors.is_empty() {
            self.projects.insert(id, contract);
        }
        project_errors
            .into_iter()
            .map(|error| format!("project `{}`: {error}", project.root().display()))
            .collect()
    }
}

fn manifest_paths(params: &Value) -> Result<Vec<PathBuf>, AnyError> {
    params
        .get("hostManifestPaths")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_data("hostManifestPaths must be an array of paths"))?
        .iter()
        .map(|path| {
            path.as_str()
                .filter(|path| !path.trim().is_empty())
                .map(PathBuf::from)
                .ok_or_else(|| invalid_data("hostManifestPaths contains an invalid path"))
        })
        .collect()
}
