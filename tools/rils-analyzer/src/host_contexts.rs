//! Host identities belong to a project, or to the independent loose-file context.
use super::*;

#[derive(Default)]
pub(super) struct HostContexts {
    pub(super) projects: HashMap<rils_frontend::ProjectId, HostContract>,
    pub(super) loose: HostContract,
    pub(super) overrides: HashMap<String, Vec<PathBuf>>,
    pub(super) loose_paths: Vec<PathBuf>,
    empty: HostContract,
}

impl HostContexts {
    #[cfg(test)]
    pub(super) fn with_loose(contract: HostContract) -> Self {
        Self {
            loose: contract,
            ..Self::default()
        }
    }
}

impl Server {
    pub(super) fn host_for_project(&self, project: &Project) -> &HostContract {
        self.compilation
            .project_id(&project_session_name(project))
            .and_then(|id| self.hosts.projects.get(&id))
            .unwrap_or(&self.hosts.empty)
    }

    pub(super) fn host_for_source(&self, source: SourceId) -> &HostContract {
        self.project_for_source(source)
            .map_or(&self.hosts.loose, |project| self.host_for_project(project))
    }
}
