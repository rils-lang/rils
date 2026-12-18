use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct PendingEdits {
    projects: HashSet<PathBuf>,
    loose: HashSet<String>,
    publish: HashSet<String>,
    started: Option<Instant>,
}

impl PendingEdits {
    /// Requests interrupt this wait. Continuous input still gets diagnostics.
    pub(super) fn wait(&self) -> Option<Duration> {
        self.started.map(|start| {
            Duration::from_millis(120)
                .saturating_sub(start.elapsed())
                .min(Duration::from_millis(25))
        })
    }

    pub(super) fn change(&mut self, server: &mut Server, params: &Value) -> Result<(), AnyError> {
        let uri = normalize_document_uri(&string_at(params, &["textDocument", "uri"])?);
        let changes = params
            .get("contentChanges")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid_data("missing contentChanges array"))?;
        let current = server.documents.get(&uri).map(|doc| doc.text.as_str());
        let version = document_version(params)?;
        if let Some(previous) = server.documents.get(&uri).and_then(|doc| doc.version)
            && version.is_some_and(|next| next <= previous)
        {
            return Err(invalid_data("document change version must increase"));
        }
        if let Some(text) = text_changes::apply(current, changes)? {
            self.record(server, uri, text, version, false)?;
        } else if let Some(doc) = server.documents.get_mut(&uri) {
            doc.version = version;
        }
        Ok(())
    }

    pub(super) fn record(
        &mut self,
        server: &mut Server,
        uri: String,
        text: String,
        version: Option<i32>,
        project_changed: bool,
    ) -> Result<(), AnyError> {
        if project_changed
            || server
                .documents
                .get(&uri)
                .is_none_or(|doc| doc.text != text)
        {
            let source = server.source_id_for_uri(&uri)?;
            let capabilities = server
                .compilation
                .sources()
                .parse_capabilities(source)
                .unwrap_or_else(|| server.paths().capabilities(&uri));
            // Parse *each* received revision: removal/reintroduction of declarations
            // and the last valid syntax must survive a burst ending in a parse error.
            let retained = server.compilation.update_editor_source(
                source,
                uri.clone(),
                text.clone(),
                capabilities,
            );
            let was_open = server
                .documents
                .get(&uri)
                .is_some_and(|doc| doc.editor.is_open);
            let mut doc = Document::pending(source, text);
            doc.editor.is_open = was_open;
            if let Some(error) = retained {
                doc.analysis = Err(error);
            }
            if project_changed || doc.analysis.is_ok() {
                if let Some(affected) = server.projects_affected_by_source(source) {
                    self.projects.extend(affected);
                } else {
                    self.loose.insert(uri.clone());
                }
            }
            server.documents.insert(uri.clone(), doc);
        }
        server.documents.get_mut(&uri).unwrap().version = version;
        self.publish.insert(uri);
        self.started.get_or_insert_with(Instant::now);
        Ok(())
    }

    pub(super) fn flush(&mut self, server: &mut Server) -> Result<(), AnyError> {
        if !self.projects.is_empty() {
            server.reanalyze_selected_projects(Some(&self.projects));
            self.publish
                .extend(server.documents.iter().filter_map(|(uri, doc)| {
                    server
                        .project_for_source(doc.source_id)
                        .filter(|project| self.projects.contains(project.root()))
                        .map(|_| uri.clone())
                }));
            self.projects.clear();
        }
        for uri in self.loose.drain() {
            let source = server.documents[&uri].source_id;
            let analysis = server.analyze_source(source, Some(&HashMap::new()));
            let mod_targets = server.standalone_mod_targets(&uri, source);
            let doc = server.documents.get_mut(&uri).unwrap();
            doc.analysis = analysis;
            doc.editor.mod_targets = mod_targets;
        }
        for uri in self.publish.drain() {
            let doc = &server.documents[&uri];
            server.publish_diagnostics(&uri, diagnostics(&doc.text, &doc.analysis))?;
        }
        self.started = None;
        Ok(())
    }
}

pub(super) fn document_version(params: &Value) -> Result<Option<i32>, AnyError> {
    params
        .pointer("/textDocument/version")
        .map(|value| {
            value
                .as_i64()
                .and_then(|number| i32::try_from(number).ok())
                .ok_or_else(|| invalid_data("document version must be an integer"))
        })
        .transpose()
}
