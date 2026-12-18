//! document state for the analyzer service.
use super::*;

impl Server {
    pub(crate) fn parse_tokens(
        &self,
        source_id: SourceId,
        tokens: Vec<rils_frontend::token::Token>,
    ) -> Result<rils_frontend::ast::Program, rils_frontend::parser::ParseError> {
        let capabilities = self
            .compilation
            .sources()
            .parse_capabilities(source_id)
            .unwrap_or(ParseCapabilities::USER);
        rils_frontend::parse_with_capabilities(
            tokens,
            rils_frontend::macros::STANDARD_NATIVE_MACROS,
            capabilities,
        )
    }

    pub(crate) fn parse_source(
        &self,
        source_id: SourceId,
    ) -> Result<rils_frontend::ast::Program, FrontendError> {
        self.compilation
            .sources()
            .try_parse(source_id)
            .ok_or_else(|| {
                FrontendError::Parse(rils_frontend::parser::ParseError {
                    message: "source is not available".into(),
                    span: Span::new(0, 0),
                })
            })?
    }

    pub(super) fn open_document(
        &mut self,
        uri: String,
        text: String,
        version: Option<i32>,
    ) -> Result<(), AnyError> {
        let uri = normalize_document_uri(&uri);
        let loaded = match self.ensure_project_loaded_for_uri(&uri) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.show_workspace_error(error.to_string())?;
                false
            }
        };
        let discovered = if loaded {
            false
        } else {
            match self.discover_document_project(&uri) {
                Ok(discovered) => discovered,
                Err(error) => {
                    self.show_workspace_error(error.to_string())?;
                    false
                }
            }
        };
        if let Some(doc) = self.documents.get_mut(&uri) {
            doc.editor.is_open = true;
        }
        let project_changed = loaded || discovered;
        let unchanged =
            !project_changed && self.documents.get(&uri).is_some_and(|doc| doc.text == text);
        self.analyze_document_update(uri.clone(), text, version, project_changed)?;
        if let Some(doc) = self.documents.get_mut(&uri) {
            doc.editor.is_open = true;
        }
        // If this workspace file was already analyzed without method hovers while unopened,
        // upgrade its cached analysis from the current project snapshot without reanalyzing.
        if unchanged
            && let Some(source_id) = self.documents.get(&uri).map(|doc| doc.source_id)
            && let Ok(prepared) = self.analyze_source(source_id, None)
            && let Some(doc) = self.documents.get_mut(&uri)
        {
            doc.analysis = Ok(prepared);
        }
        Ok(())
    }

    pub(super) fn update_document(&mut self, uri: String, text: String) -> Result<(), AnyError> {
        self.analyze_document_update(normalize_document_uri(&uri), text, None, false)
    }

    fn analyze_document_update(
        &mut self,
        uri: String,
        text: String,
        version: Option<i32>,
        project_changed: bool,
    ) -> Result<(), AnyError> {
        let mut edits = PendingEdits::default();
        edits.record(self, uri, text, version, project_changed)?;
        edits.flush(self)
    }

    pub(super) fn close_document(&mut self, uri: String) -> Result<(), AnyError> {
        let uri = normalize_document_uri(&uri);
        if self.workspace_documents.contains(&uri) {
            if let Some(doc) = self.documents.get_mut(&uri) {
                doc.editor.is_open = false;
            }
            let path = file_uri_to_path(&uri)
                .ok_or_else(|| invalid_data("workspace document must have a file URI"))?;
            match fs::read_to_string(&path) {
                Ok(text) => self.update_document(uri.clone(), text)?,
                Err(error) => {
                    // An unavailable file must not leave an unsaved declaration overlay behind.
                    self.update_document(uri.clone(), String::new())?;
                    self.show_workspace_error(format!(
                        "failed to restore closed source `{}`: {error}",
                        path.display()
                    ))?;
                }
            }
        } else {
            self.documents.remove(&uri);
        }
        self.publish_diagnostics(&uri, Vec::new())
    }

    pub(super) fn source_id_for_uri(&mut self, uri: &str) -> Result<SourceId, AnyError> {
        if let Some(document) = self.documents.get(uri) {
            return Ok(document.source_id);
        }
        if let Some(source) = self.compilation.sources().source_id(uri) {
            return Ok(source);
        }
        let source_id = SourceId::new(self.next_source_id);
        self.next_source_id = self.next_source_id.checked_add(1).ok_or_else(|| {
            invalid_data("source identity capacity exhausted; restart the analyzer")
        })?;
        Ok(source_id)
    }

    pub(super) fn parsed_document(
        &self,
        document: &Document,
    ) -> Option<rils_frontend::ast::Program> {
        if self
            .compilation
            .sources()
            .source_text(document.source_id)
            .is_some_and(|source| source == document.text)
        {
            return self.parse_source(document.source_id).ok();
        }
        let tokens = lex_with_source_id(&document.text, document.source_id).ok()?;
        self.parse_tokens(document.source_id, tokens).ok()
    }

    pub(super) fn publish_all_diagnostics(&mut self) -> Result<(), AnyError> {
        let diagnostics = self
            .documents
            .iter()
            .map(|(uri, document)| (uri.clone(), diagnostics(&document.text, &document.analysis)))
            .collect::<Vec<_>>();
        for (uri, diagnostics) in diagnostics {
            self.publish_diagnostics(&uri, diagnostics)?;
        }
        Ok(())
    }

    pub(super) fn publish_diagnostics(
        &self,
        uri: &str,
        diagnostics: Vec<Value>,
    ) -> Result<(), AnyError> {
        let mut params = json!({ "uri": uri, "diagnostics": diagnostics });
        if let Some(version) = self.documents.get(uri).and_then(|doc| doc.version) {
            params["version"] = version.into();
        }
        self.connection
            .sender
            .send(Message::Notification(Notification::new(
                "textDocument/publishDiagnostics".to_owned(),
                params,
            )))?;
        Ok(())
    }

    pub(super) fn document<'a>(
        &'a self,
        params: &Value,
    ) -> Result<(String, &'a Document), AnyError> {
        let uri = normalize_document_uri(&string_at(params, &["textDocument", "uri"])?);
        let document = self
            .documents
            .get(&uri)
            .ok_or_else(|| invalid_data(format!("document is not open: {uri}")))?;
        Ok((uri, document))
    }

    pub(super) fn document_and_offset<'a>(
        &'a self,
        params: &Value,
    ) -> Result<(String, &'a Document, usize), AnyError> {
        let (uri, document) = self.document(params)?;
        let line = u32_at(params, &["position", "line"])?;
        let character = u32_at(params, &["position", "character"])?;
        let offset = offset(&document.text, line, character);
        Ok((uri, document, offset))
    }
}
