use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use lsp_server::{Connection, Message, Notification, Request, Response};
use rils_frontend::{
    CompilationSession, DefinitionData, FrontendError, FunctionSignature, ProjectSemanticIndex,
    SourceId, Span, Type,
    analysis::{
        DiagnosticSeverity, DocumentAnalysis, SymbolContainer, SymbolKind, SymbolOccurrence,
    },
    ast::Stmt,
    lexer::{lex, lex_with_source_id},
    parser::{ParseCapabilities, parse},
};
use rils_host::{HOST_CONTRACT_ABI_VERSION, HostContract};
use rils_project::Project;
use serde_json::{Value, json};

type AnyError = Box<dyn Error + Send + Sync>;

use rils_frontend::semantic::DeclarationTypeResolver;

mod document_analysis;
mod document_state;
mod edit_batch;
use edit_batch::PendingEdits;
mod edit_recovery;
mod host_contexts;
mod host_manifests;
use host_contexts::HostContexts;
mod lifecycle;
mod mod_tree;
mod server_state;
use server_state::{Document, Server};
mod project_completion;
mod project_index;
mod project_paths;
mod project_semantics;
mod workspace_loading;

fn main() -> Result<(), AnyError> {
    lifecycle::start()
}

fn project_session_name(project: &Project) -> String {
    project.root().to_string_lossy().into_owned()
}

mod builtin_documents;
mod completion;
mod doc_comments;
mod doc_links;
mod inlay_hints;
mod navigation;
mod rename;
mod signature_help;
mod support;
mod symbols;
mod text_changes;
mod workspace;
mod workspace_symbols;

use support::*;

#[cfg(test)]
use workspace::workspace_projects;

#[cfg(test)]
#[path = "../tests/unit/analyzer.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/unit/workspace.rs"]
mod workspace_tests;

#[cfg(test)]
#[path = "../tests/unit/reexports.rs"]
mod reexport_tests;

#[cfg(test)]
#[path = "../tests/unit/edit_revisions.rs"]
mod edit_revision_tests;

#[cfg(test)]
#[path = "../tests/unit/inherited_members.rs"]
mod inherited_member_tests;

#[cfg(test)]
#[path = "../tests/unit/workspace_symbol_and_rename.rs"]
mod workspace_symbol_and_rename_tests;

#[cfg(test)]
#[path = "../tests/unit/explicit_mod_and_package_roots.rs"]
mod explicit_mod_and_package_roots_tests;

#[cfg(test)]
#[path = "../tests/unit/doc_comments.rs"]
mod doc_comment_tests;
