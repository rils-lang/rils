//! State owned by one language-server session.
use super::*;

use rils_frontend::token::Token;
use std::cell::OnceCell;

#[derive(Default)]
pub(super) struct EditorCache {
    pub(super) recovered: OnceCell<Option<Box<edit_recovery::RecoveredDocument>>>,
    pub(super) declarations: OnceCell<DeclarationTypeResolver>,
    pub(super) mod_targets: HashMap<Span, String>,
    pub(super) is_open: bool,
    tokens: OnceCell<Option<Vec<Token>>>,
}

pub(super) struct Document {
    pub(super) source_id: SourceId,
    pub(super) version: Option<i32>,
    pub(super) text: String,
    pub(super) analysis: Result<Arc<DocumentAnalysis>, FrontendError>,
    pub(super) editor: EditorCache,
}

impl Document {
    /// Original tokens for this edit; the project export snapshot may describe an older revision.
    pub(super) fn tokens(&self) -> Option<&[Token]> {
        self.editor
            .tokens
            .get_or_init(|| lex_with_source_id(&self.text, self.source_id).ok())
            .as_deref()
    }

    /// Insert text before rebuilding project syntax. Reanalysis completes
    /// synchronously before this temporary result can be queried or published.
    pub(super) fn pending(source_id: SourceId, text: String) -> Self {
        Self {
            source_id,
            version: None,
            text,
            analysis: Ok(Arc::default()),
            editor: Default::default(),
        }
    }
}

pub(super) struct Server {
    pub(super) connection: Connection,
    pub(super) documents: HashMap<String, Document>,
    pub(super) workspace_documents: HashSet<String>,
    pub(super) hosts: HostContexts,
    pub(super) projects: Vec<Project>,
    pub(super) project_paths: OnceCell<project_paths::ProjectPaths>,
    pub(super) compilation: CompilationSession,
    pub(super) next_source_id: u32,
}
