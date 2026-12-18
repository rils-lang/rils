//! lifecycle for the analyzer service.
use super::*;

pub(super) fn start() -> Result<(), AnyError> {
    let (connection, io_threads) = Connection::stdio();
    let capabilities = json!({
        "textDocumentSync": 2,
        "definitionProvider": true,
        "referencesProvider": true,
        "hoverProvider": true,
        "signatureHelpProvider": {
            "triggerCharacters": ["(", "[", "{", ",", ";"]
        },
        "completionProvider": {
            "triggerCharacters": [":", ".", "#", "!", " ", "{", ","]
        },
        "inlayHintProvider": true,
        "documentSymbolProvider": true,
        "workspaceSymbolProvider": true,
        "renameProvider": {
            "prepareProvider": true
        },
        "semanticTokensProvider": {
            "legend": {
                "tokenTypes": [
                    "variable", "parameter", "function", "type", "class",
                    "enum", "interface", "property", "method", "enumMember", "namespace",
                    "keyword", "macro"
                ],
                "tokenModifiers": ["declaration"]
            },
            "full": true
        }
    });
    let initialization = connection.initialize(capabilities)?;

    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server.load_projects(&initialization)?;
    server.load_host_manifests(&initialization)?;
    server.load_workspace()?;
    let builtin_documents = initialization.pointer("/initializationOptions/builtinDocuments")
        == Some(&Value::Bool(true));
    server.run(builtin_documents)?;
    // Close the outgoing channel before waiting for its writer thread.
    drop(server);
    io_threads.join()?;
    Ok(())
}

impl Server {
    pub(super) fn run(&mut self, builtin_documents: bool) -> Result<(), AnyError> {
        let mut shutting_down = false;
        let mut edits = PendingEdits::default();
        loop {
            let message = if let Some(wait) = edits.wait() {
                if wait.is_zero() {
                    edits.flush(self)?;
                    continue;
                }
                match self.connection.receiver.recv_timeout(wait) {
                    Ok(message) => message,
                    Err(_) => {
                        edits.flush(self)?;
                        continue;
                    }
                }
            } else if let Ok(message) = self.connection.receiver.recv() {
                message
            } else {
                return Ok(());
            };
            // Preserve wire order across queries, close/reopen and host changes.
            if !matches!(&message, Message::Notification(n) if n.method == "textDocument/didChange")
            {
                edits.flush(self)?;
            }
            match message {
                Message::Request(request) => {
                    if shutting_down {
                        self.connection
                            .sender
                            .send(Message::Response(Response::new_err(
                                request.id,
                                -32600,
                                "server is shutting down".into(),
                            )))?;
                        continue;
                    }
                    if request.method == "shutdown" {
                        self.connection
                            .sender
                            .send(Message::Response(Response::new_ok(request.id, Value::Null)))?;
                        shutting_down = true;
                        continue;
                    }
                    self.handle_request(request, builtin_documents)?;
                }
                Message::Notification(notification) => {
                    if notification.method == "exit" {
                        return Ok(());
                    }
                    if shutting_down {
                        continue;
                    }
                    let method = notification.method.clone();
                    if let Err(error) = self.dispatch_notification(notification, &mut edits) {
                        self.show_workspace_error(format!(
                            "Rils notification `{method}` failed: {error}"
                        ))?;
                    }
                }
                Message::Response(_) => {}
            }
        }
    }

    #[cfg(test)]
    pub(super) fn handle_notification(
        &mut self,
        notification: Notification,
    ) -> Result<(), AnyError> {
        let mut edits = PendingEdits::default();
        self.dispatch_notification(notification, &mut edits)?;
        edits.flush(self)
    }

    fn dispatch_notification(
        &mut self,
        notification: Notification,
        edits: &mut PendingEdits,
    ) -> Result<(), AnyError> {
        match notification.method.as_str() {
            "textDocument/didOpen" => {
                let uri = string_at(&notification.params, &["textDocument", "uri"])?;
                let text = string_at(&notification.params, &["textDocument", "text"])?;
                self.open_document(
                    uri,
                    text,
                    edit_batch::document_version(&notification.params)?,
                )?;
            }
            "textDocument/didChange" => {
                edits.change(self, &notification.params)?;
            }
            "textDocument/didClose" => {
                let uri = normalize_document_uri(&string_at(
                    &notification.params,
                    &["textDocument", "uri"],
                )?);
                self.close_document(uri)?;
            }
            "rils/hostManifestChanged" => {
                if let Err(error) = self.reload_host_manifests(&notification.params) {
                    self.connection
                        .sender
                        .send(Message::Notification(Notification::new(
                            "window/showMessage".to_owned(),
                            json!({
                                "type": 1,
                                "message": format!("Rils host manifest reload failed: {error}"),
                            }),
                        )))?;
                }
                self.reanalyze_loaded_projects();
                self.publish_all_diagnostics()?;
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn handle_request(
        &self,
        request: Request,
        builtin_documents: bool,
    ) -> Result<(), AnyError> {
        let result = match request.method.as_str() {
            "textDocument/definition" => self.definition(&request.params, builtin_documents),
            "textDocument/references" => self.references(&request.params),
            "rils/builtinDocument" => builtin_documents::content(&request.params),
            "textDocument/hover" => self.hover(&request.params),
            "textDocument/signatureHelp" => self.signature_help(&request.params),
            "textDocument/completion" => self.completion(&request.params),
            "textDocument/inlayHint" => self.inlay_hints(&request.params, builtin_documents),
            "textDocument/documentSymbol" => self.document_symbols(&request.params),
            "workspace/symbol" => self.workspace_symbols(&request.params),
            "textDocument/prepareRename" => self.prepare_rename(&request.params),
            "textDocument/rename" => self.rename(&request.params),
            "textDocument/semanticTokens/full" => self.semantic_tokens(&request.params),
            _ => {
                self.connection
                    .sender
                    .send(Message::Response(Response::new_err(
                        request.id,
                        -32601,
                        format!("unsupported request: {}", request.method),
                    )))?;
                return Ok(());
            }
        };

        let response = match result {
            Ok(value) => Response::new_ok(request.id, value),
            Err(error) => {
                let code = if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::InvalidData)
                {
                    -32602
                } else {
                    -32603
                };
                Response::new_err(request.id, code, error.to_string())
            }
        };
        self.connection.sender.send(Message::Response(response))?;
        Ok(())
    }
}
