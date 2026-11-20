//! Immutable declarations and exports produced by one project analysis.
use super::*;
use crate::{exports::ExportTable, semantic::DeclarationTypeResolver};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct ProjectSemanticSnapshot {
    pub(super) analysis: DocumentAnalysis,
    declarations: DeclarationTypeResolver,
    exports: Arc<ExportTable>,
    public_exports: Arc<ExportTable>,
    visible_exports: Arc<ExportTable>,
}

impl ProjectSemanticSnapshot {
    pub(super) fn new(
        analysis: DocumentAnalysis,
        declarations: DeclarationTypeResolver,
        units: &[(SourceId, Vec<String>, crate::ast::Program)],
        host_functions: &HashMap<String, FunctionSignature>,
        host_types: &HashSet<String>,
        inherited: &ExportTable,
    ) -> Self {
        let mut exports = ExportTable::new();
        for (_, path, program) in units {
            collect_exports(program, path, Some(&analysis), &mut exports);
        }
        crate::exports::extend_external_functions(&mut exports, host_functions, host_types);
        resolve_reexports(
            &mut exports,
            units
                .iter()
                .map(|(_, path, program)| (path.as_slice(), program)),
        );
        let public_exports = Arc::new(crate::exports::public_exports(&exports));
        let exports = Arc::new(exports);
        let visible_exports = if inherited.is_empty() {
            exports.clone()
        } else {
            let mut visible = exports.as_ref().clone();
            for (path, items) in inherited {
                visible
                    .entry(path.clone())
                    .or_default()
                    .extend(items.iter().cloned());
            }
            Arc::new(visible)
        };
        Self {
            analysis,
            declarations,
            exports,
            public_exports,
            visible_exports,
        }
    }

    pub fn analysis(&self) -> &DocumentAnalysis {
        &self.analysis
    }
    pub fn declarations(&self) -> &DeclarationTypeResolver {
        &self.declarations
    }
    /// Own declarations, including private bindings for queries inside this project.
    pub fn exports(&self) -> &Arc<ExportTable> {
        &self.exports
    }
    /// Only the public surface may be consumed by another project.
    pub fn public_exports(&self) -> &Arc<ExportTable> {
        &self.public_exports
    }
    pub fn visible_exports(&self) -> &Arc<ExportTable> {
        &self.visible_exports
    }
}
