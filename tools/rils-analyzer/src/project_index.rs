//! Queries borrow the frontend session's revision-checked project snapshots.
use super::*;
use rils_frontend::{ProjectSemanticSnapshot, exports::ExportTable};
use std::sync::Arc;

impl Server {
    pub(super) fn project_snapshot(
        &self,
        project: &Project,
    ) -> Option<&Arc<ProjectSemanticSnapshot>> {
        let id = self
            .compilation
            .project_id(&project_session_name(project))?;
        self.compilation
            .project_snapshot(id, self.host_for_project(project))
    }

    pub(super) fn external_exports_for_source(&self, source: SourceId) -> Arc<ExportTable> {
        self.project_for_source(source)
            .and_then(|project| self.project_snapshot(project))
            .map(|snapshot| snapshot.visible_exports().clone())
            .unwrap_or_default()
    }
}
