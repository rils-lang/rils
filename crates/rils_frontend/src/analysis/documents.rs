//! Source-owned views of the final project result. Partition once, after all
//! project checks; keep module-specific completion context from the unit pass.
use super::*;

impl DocumentAnalysis {
    /// The preliminary module pass supplies resolved export types and identities.
    pub(crate) fn into_export_context(self) -> Self {
        Self {
            symbols: self
                .symbols
                .into_iter()
                .filter(|s| s.is_definition)
                .collect(),
            def_map: self.def_map,
            ..Self::default()
        }
    }

    /// Project and standalone editors expose only occurrences spelled in their document.
    pub fn retain_document_occurrences(&mut self, source: SourceId) {
        self.symbols
            .retain(|symbol| symbol.span.source == source && !symbol.is_derive_generated);
        self.inlay_hints.retain(|hint| hint.span.source == source);
    }

    pub(crate) fn document_context(&self) -> Self {
        Self {
            native_trait_members: self.native_trait_members.clone(),
            unsatisfied_builtin_members: self.unsatisfied_builtin_members.clone(),
            declared_trait_members: self.declared_trait_members.clone(),
            declared_fields: self.declared_fields.clone(),
            ..Self::default()
        }
    }

    pub(crate) fn into_documents(
        self,
        mut documents: HashMap<SourceId, Self>,
    ) -> HashMap<SourceId, Self> {
        macro_rules! distribute_vec {
            ($field:ident, $item:ident => $source:expr) => {
                for $item in self.$field {
                    documents.entry($source).or_default().$field.push($item);
                }
            };
        }
        macro_rules! distribute_map {
            ($field:ident, $key:ident => $source:expr) => {
                for ($key, value) in self.$field {
                    documents
                        .entry($source)
                        .or_default()
                        .$field
                        .insert($key, value);
                }
            };
        }
        distribute_vec!(lexical_scopes, scope => scope.span.source);
        distribute_map!(module_imports, span => span.source);
        distribute_map!(associated_owners, span => span.source);
        distribute_map!(method_sites, span => span.source);
        distribute_map!(bound_trait_members, id => id.source);
        distribute_vec!(diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(ownership_diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(generic_ownership_diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(generic_type_diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(callable_diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(visibility_diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(impl_coherence_diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(checked_type_diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(pattern_diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(data_diagnostics, diagnostic => diagnostic.span.source);
        distribute_vec!(layout_diagnostics, diagnostic => diagnostic.span.source);
        distribute_map!(generic_shared_projections, body => body.0.source);
        for symbol in self
            .symbols
            .into_iter()
            .filter(|symbol| !symbol.is_derive_generated)
        {
            documents
                .entry(symbol.span.source)
                .or_default()
                .symbols
                .push(symbol);
        }
        distribute_vec!(inlay_hints, hint => hint.span.source);
        distribute_vec!(verified_trait_impls, id => id.source);
        distribute_vec!(verified_trait_impl_spans, span => span.source);
        for (source, definitions) in self.def_map.into_documents() {
            documents.entry(source).or_default().def_map = definitions;
        }
        for (source, types) in self.typeck_results.into_documents() {
            documents.entry(source).or_default().typeck_results = types;
        }
        for (source, hosts) in self.host_type_resolutions.into_documents() {
            documents.entry(source).or_default().host_type_resolutions = hosts;
        }
        for document in documents.values_mut() {
            // Declaration revisions include dependencies, not just this document.
            document.source_revisions = self.source_revisions.clone();
        }
        documents
    }
}
