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
        external_exports: &HashMap<String, Vec<rils_frontend::analysis::ExternalModuleExport>>,
    ) -> Result<Arc<DocumentAnalysis>, FrontendError> {
        let program = self
            .compilation
            .sources()
            .parse_result(source_id)
            .expect("document source is registered")
            .map_err(Clone::clone)?;
        if let Some(project) = self.project_for_source(source_id)
            && let Some(snapshot) = self.project_snapshot(project)
            && let Some(document) = snapshot.document(source_id)
        {
            return Ok(document.clone());
        }
        Ok(Arc::new(self.analyze_program(
            source_id,
            program,
            external_exports,
            true,
        )))
    }

    pub(super) fn analyze_document_text(
        &self,
        source_id: SourceId,
        text: &str,
        external_exports: &rils_frontend::exports::ExportTable,
    ) -> Result<DocumentAnalysis, FrontendError> {
        let tokens = lex_with_source_id(text, source_id).map_err(FrontendError::Lex)?;
        let program = self
            .parse_tokens(source_id, tokens)
            .map_err(FrontendError::Parse)?;
        Ok(self.analyze_program(source_id, &program, external_exports, false))
    }

    fn analyze_program(
        &self,
        source_id: SourceId,
        program: &rils_frontend::ast::Program,
        external_exports: &rils_frontend::exports::ExportTable,
        persistent: bool,
    ) -> DocumentAnalysis {
        #[cfg(test)]
        DOCUMENT_ANALYSES.update(|count| count + 1);
        let module_path = self
            .compilation
            .sources()
            .source_file(source_id)
            .and_then(|file| file_uri_to_path(&file.name))
            .and_then(|path| self.project_for_source(source_id)?.module_for_file(&path))
            .map(|file| {
                file.module_path
                    .split("::")
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut scoped;
        let mut role_error = None;
        let program = if rils_frontend::source_file::kind(program)
            == rils_frontend::source_file::FileKind::Script
            && self
                .project_for_source(source_id)
                .is_none_or(|project| project.origin() == ProjectOrigin::Workspace)
        {
            scoped = program.clone();
            role_error =
                rils_frontend::source_file::prepare_entry(&mut scoped, source_id, false).err();
            &scoped
        } else {
            program
        };
        let mut declarations = self
            .document_declarations(source_id, &module_path, program)
            .unwrap_or_else(|| {
                rils_frontend::semantic::DeclarationTypeResolver::from_programs([(
                    module_path.as_slice(),
                    program,
                )])
            });
        if persistent {
            declarations.retain_source_identities(self.compilation.sources(), program);
        }
        let mut analysis = rils_frontend::analyze_module_with_host_and_declarations(
            program,
            source_id,
            &module_path,
            self.host_for_source(source_id),
            external_exports,
            &declarations,
        );
        // Lowering also produces declarations in synthetic source files. Their
        // byte offsets do not belong to this document.
        analysis
            .symbols
            .retain(|symbol| symbol.span.source == source_id);
        analysis
            .inlay_hints
            .retain(|hint| hint.span.source == source_id);
        analysis.diagnostics.extend(role_error);
        analysis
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
            if index.entry_source() != Some(source) {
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
        Some(
            rils_frontend::semantic::DeclarationTypeResolver::from_programs(
                units
                    .iter()
                    .map(|(path, program)| (path.as_slice(), *program)),
            ),
        )
    }
}
