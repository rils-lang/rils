//! Lexical name queries for editor completion. Uses the resolver's actual scopes.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisibleName {
    module_data: bool,
    /// True when this name is a non-prelude standard-library struct, enum, or trait
    /// exposed only in the implicit root builtin scope (not explicitly imported via `use`).
    pub is_non_prelude_builtin: bool,
    pub name: String,
    pub canonical_path: Option<String>,
    pub kind: SymbolKind,
    pub definition_span: Option<Span>,
    pub definition_id: Option<SymbolId>,
    pub inferred_type: Option<Type>,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LexicalScope {
    pub(super) span: Span,
    depth: usize,
    module: Vec<String>,
    names: Vec<VisibleName>,
}

impl Analyzer {
    pub(super) fn record_scope(&mut self, span: Span) {
        if self.mode != AnalysisMode::ExportOnly && !self.inside_derive {
            self.record_scope_at(span, self.scopes.len() - 1);
        }
    }

    pub(super) fn record_root_scopes(&mut self, span: Span) {
        if self.mode == AnalysisMode::ExportOnly {
            return;
        }
        for depth in 0..self.scopes.len() {
            self.record_scope_at(span, depth);
        }
    }

    fn record_scope_at(&mut self, span: Span, depth: usize) {
        let names = self
            .scopes
            .get(depth)
            .into_iter()
            .flatten()
            .filter(|(name, _)| !name.starts_with("#rils_"))
            .map(|(name, definition)| {
                let is_non_prelude_builtin = depth == 0
                    && definition.span.is_none()
                    && definition.id.is_none()
                    && definition.external_function.is_none()
                    && definition.container.is_none()
                    && rils_builtins::builtin(name).is_some_and(|builtin| {
                        matches!(
                            builtin.kind,
                            rils_builtins::BuiltinKind::Struct
                                | rils_builtins::BuiltinKind::Enum
                                | rils_builtins::BuiltinKind::Trait
                        )
                    })
                    && !rils_builtins::builtin_module_members("prelude").contains(&name.as_str());
                let export = self
                    .export_lookup
                    .get_for_definition(definition.span, definition.external_function.as_ref());
                VisibleName {
                    module_data: export.is_some_and(|e| e.kind == SymbolKind::Variable),
                    is_non_prelude_builtin,
                    name: name.clone(),
                    canonical_path: definition.canonical_path.clone(),
                    kind: definition.kind,
                    definition_span: definition.span,
                    definition_id: definition.id,
                    inferred_type: export
                        .and_then(|export| export.inferred_type.clone())
                        .or_else(|| definition.native_trait_type()),
                    detail: export.and_then(|export| export.detail.clone()),
                }
            })
            .collect();
        self.result.lexical_scopes.push(LexicalScope {
            span,
            depth: depth + 1,
            module: self.module_path.clone(),
            names,
        });
    }
}

impl DocumentAnalysis {
    /// Module owning the innermost scope at the query site, including inline modules.
    pub fn lexical_module(&self, source: SourceId, offset: usize) -> Option<&[String]> {
        self.lexical_scopes
            .iter()
            .filter(|scope| {
                scope.span.source == source && scope.span.start <= offset && offset < scope.span.end
            })
            .max_by_key(|scope| scope.depth)
            .map(|scope| scope.module.as_slice())
    }

    /// Look up a single visible name at `(source, offset)` without cloning unrelated bindings.
    pub(super) fn lookup_visible_name(
        &self,
        source: SourceId,
        offset: usize,
        target_name: &str,
        defs_by_id: &HashMap<SymbolId, usize>,
        defs_by_span: &HashMap<Span, usize>,
    ) -> Option<VisibleName> {
        let mut scopes = self
            .lexical_scopes
            .iter()
            .filter(|scope| {
                scope.span.source == source && scope.span.start <= offset && offset < scope.span.end
            })
            .collect::<Vec<_>>();
        scopes.sort_by_key(|scope| std::cmp::Reverse(scope.depth));
        let module = scopes.first().map(|scope| &scope.module);
        for scope in scopes {
            for name in &scope.names {
                if name.name != target_name {
                    continue;
                }
                if !name.module_data
                    && matches!(name.kind, SymbolKind::Variable | SymbolKind::Parameter)
                    && (Some(&scope.module) != module
                        || name
                            .definition_span
                            .is_some_and(|span| span.source == source && span.end > offset))
                {
                    continue;
                }
                let mut result = name.clone();
                let symbol = result
                    .definition_id
                    .and_then(|id| defs_by_id.get(&id).copied())
                    .or_else(|| {
                        result
                            .definition_span
                            .and_then(|span| defs_by_span.get(&span).copied())
                    })
                    .map(|idx| &self.symbols[idx]);
                if let Some(symbol) = symbol {
                    result.inferred_type = symbol.inferred_type.clone().or(result.inferred_type);
                    result.detail = symbol.detail.clone().or(result.detail);
                }
                return Some(result);
            }
        }
        None
    }

    /// Visible bindings, with inner scopes taking precedence and later locals excluded.
    /// Definition identities are retained through aliases and glob imports.
    pub fn visible_names(&self, source: SourceId, offset: usize) -> Vec<VisibleName> {
        let mut scopes = self
            .lexical_scopes
            .iter()
            .filter(|scope| {
                scope.span.source == source && scope.span.start <= offset && offset < scope.span.end
            })
            .collect::<Vec<_>>();
        scopes.sort_by_key(|scope| std::cmp::Reverse(scope.depth));
        let module = scopes.first().map(|scope| &scope.module);
        let mut defs_by_id = HashMap::new();
        let mut defs_by_span = HashMap::new();
        for (idx, symbol) in self.symbols.iter().enumerate() {
            if !symbol.is_definition {
                continue;
            }
            if let Some(id) = symbol.symbol_id {
                defs_by_id.entry(id).or_insert(idx);
            }
            defs_by_span.entry(symbol.span).or_insert(idx);
        }
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        for scope in scopes {
            for name in &scope.names {
                if !name.module_data
                    && matches!(name.kind, SymbolKind::Variable | SymbolKind::Parameter)
                    && (Some(&scope.module) != module
                        || name
                            .definition_span
                            .is_some_and(|span| span.source == source && span.end > offset))
                {
                    continue;
                }
                if !seen.insert(&name.name) {
                    continue;
                }
                let mut name = name.clone();
                let symbol = name
                    .definition_id
                    .and_then(|id| defs_by_id.get(&id).copied())
                    .or_else(|| {
                        name.definition_span
                            .and_then(|span| defs_by_span.get(&span).copied())
                    })
                    .map(|idx| &self.symbols[idx]);
                if let Some(symbol) = symbol {
                    name.inferred_type = symbol.inferred_type.clone().or(name.inferred_type);
                    name.detail = symbol.detail.clone().or(name.detail);
                }
                result.push(name);
            }
        }
        result.sort_by(|a, b| a.name.cmp(&b.name));
        result
    }
}
