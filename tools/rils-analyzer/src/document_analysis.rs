//! Current document analysis and recovery share the owning project's declarations.
use super::*;

#[cfg(test)]
thread_local! {
    pub(super) static DOCUMENT_ANALYSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Server {
    /// Document results always describe the current revision. Last-valid syntax
    /// is retained separately for project exports, never for current source ranges.
    pub(crate) fn analyze_source(
        &self,
        source_id: SourceId,
        external_exports: Option<
            &HashMap<String, Vec<rils_frontend::analysis::ExternalModuleExport>>,
        >,
    ) -> Result<Arc<DocumentAnalysis>, FrontendError> {
        self.analyze_source_with_hovers(source_id, external_exports, true)
    }

    pub(crate) fn analyze_source_with_hovers(
        &self,
        source_id: SourceId,
        external_exports: Option<
            &HashMap<String, Vec<rils_frontend::analysis::ExternalModuleExport>>,
        >,
        prepare_hovers: bool,
    ) -> Result<Arc<DocumentAnalysis>, FrontendError> {
        let program = self
            .compilation
            .sources()
            .parse_result(source_id)
            .expect("document source is registered")
            .map_err(Clone::clone)?;
        if let Some(project) = self.project_for_source(source_id)
            && let Some(snapshot) = self.project_snapshot(project)
        {
            let document = if prepare_hovers {
                snapshot.document(source_id)
            } else {
                snapshot.document_raw(source_id)
            };
            if let Some(document) = document {
                return Ok(document.clone());
            }
        }
        let owned_exports;
        let exports = match external_exports {
            Some(exports) => exports,
            None => {
                owned_exports = self.external_exports_for_source(source_id);
                owned_exports.as_ref()
            }
        };
        Ok(Arc::new(
            self.analyze_program(source_id, program, exports, true).0,
        ))
    }

    pub(super) fn analyze_document_text(
        &self,
        source_id: SourceId,
        text: &str,
        external_exports: &rils_frontend::exports::ExportTable,
    ) -> Result<(DocumentAnalysis, DeclarationTypeResolver), FrontendError> {
        let tokens = lex_with_source_id(text, source_id).map_err(FrontendError::Lex)?;
        let program = self
            .parse_tokens(source_id, tokens)
            .map_err(FrontendError::Parse)?;
        Ok(self.analyze_program(source_id, &program, external_exports, false))
    }

    pub(super) fn analyze_program(
        &self,
        source_id: SourceId,
        program: &rils_frontend::ast::Program,
        external_exports: &rils_frontend::exports::ExportTable,
        persistent: bool,
    ) -> (DocumentAnalysis, DeclarationTypeResolver) {
        #[cfg(test)]
        DOCUMENT_ANALYSES.update(|count| count + 1);
        let module_path = self.document_module(source_id);
        let mut scoped;
        let mut role_error = None;
        let program = if rils_frontend::source_file::kind(program)
            == rils_frontend::source_file::FileKind::Script
        {
            scoped = program.clone();
            role_error =
                rils_frontend::source_file::prepare_entry(&mut scoped, source_id, false).err();
            &scoped
        } else {
            program
        };
        let mut declarations = self.declarations_for_program(source_id, &module_path, program);
        if persistent {
            declarations.retain_source_identities(self.compilation.sources(), program);
        }
        let mut analysis = rils_frontend::analyze_module_with_host_and_declarations_for_editor(
            program,
            source_id,
            &module_path,
            self.host_for_source(source_id),
            external_exports,
            &declarations,
        );
        analysis.retain_document_occurrences(source_id);
        declarations.extend_host_contract(self.host_for_source(source_id));
        analysis.prepare_method_hovers(&declarations);
        analysis.diagnostics.extend(role_error);
        (analysis, declarations)
    }

    pub(super) fn document_module(&self, source_id: SourceId) -> Vec<String> {
        self.project_for_source(source_id)
            .and_then(|project| self.project_semantics(project))
            .and_then(|index| index.module(source_id))
            .map(|module| {
                module
                    .path
                    .split("::")
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    }

    fn declarations_for_program(
        &self,
        source_id: SourceId,
        module_path: &[String],
        program: &rils_frontend::ast::Program,
    ) -> DeclarationTypeResolver {
        self.document_declarations(source_id, module_path, program)
            .unwrap_or_else(|| {
                rils_frontend::semantic::DeclarationTypeResolver::from_programs([(
                    module_path,
                    program,
                )])
            })
    }

    pub(super) fn completion_declarations<'a>(
        &'a self,
        document: &'a Document,
    ) -> Option<&'a DeclarationTypeResolver> {
        if let Some(view) = self.recovered_document(document) {
            return Some(&view.declarations);
        }
        let source = document.source_id;
        let Ok(program) = self.compilation.sources().parse_result(source)? else {
            return self
                .project_for_source(source)
                .and_then(|project| self.project_snapshot(project))
                .map(|snapshot| snapshot.declarations());
        };
        if let Some(project) = self.project_for_source(source)
            && let Some(snapshot) = self.project_snapshot(project)
            && snapshot.document(source).is_some()
            && rils_frontend::source_file::kind(program)
                != rils_frontend::source_file::FileKind::Script
        {
            return Some(snapshot.declarations());
        }
        Some(document.editor.declarations.get_or_init(|| {
            self.declarations_for_program(source, &self.document_module(source), program)
        }))
    }

    fn document_declarations(
        &self,
        source: SourceId,
        module_path: &[String],
        program: &rils_frontend::ast::Program,
    ) -> Option<rils_frontend::semantic::DeclarationTypeResolver> {
        let project = self.project_for_source(source)?;
        let id = self
            .compilation
            .project_id(&project_session_name(project))?;
        let index = self.compilation.project(id)?;
        let syntax = self.compilation.project_syntax(id)?;
        let mut units = Vec::new();
        // Substitute the current/recovered text for its older project snapshot.
        // Other modules may deliberately retain their last valid declarations.
        for root in syntax.roots() {
            let root_source = root.statements.first().map(|stmt| stmt.span().source);
            if index.entry_source() != Some(source) && root_source != Some(source) {
                units.push((Vec::new(), root));
            }
        }
        for (module, cached) in syntax.modules() {
            let module = index.module_graph().module(module)?;
            if module.source != Some(source) {
                units.push((
                    module
                        .path
                        .split("::")
                        .filter(|part| !part.is_empty())
                        .map(str::to_owned)
                        .collect(),
                    cached,
                ));
            }
        }
        units.push((module_path.to_vec(), program));
        let declarations = rils_frontend::semantic::DeclarationTypeResolver::from_project_programs(
            units
                .iter()
                .map(|(path, program)| (path.as_slice(), *program)),
            index.module_graph(),
        );
        Some(declarations)
    }
}
