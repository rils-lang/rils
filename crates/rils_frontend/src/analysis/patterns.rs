//! Resolve pattern names while their lexical and module scopes are both available.
use super::*;
use crate::{ast::BindingKind, constant_data::ConstantData};

impl Analyzer {
    pub(super) fn pattern(&mut self, pattern: &Pattern) -> Option<Pattern> {
        let mut bound = HashMap::new();
        self.pattern_in_branch(pattern, &mut bound, None)
    }

    fn pattern_in_branch(
        &mut self,
        pattern: &Pattern,
        bound: &mut HashMap<String, (Span, SymbolId, bool)>,
        canonical_or: Option<&HashMap<String, (Span, SymbolId, bool)>>,
    ) -> Option<Pattern> {
        let semantic_path = self
            .pattern_ids
            .get(pattern)
            .and_then(|id| self.host_type_resolutions.pattern_path(id))
            .map(<[String]>::to_vec);
        if let Pattern::Path { path, span }
        | Pattern::TupleVariant { path, span, .. }
        | Pattern::Record { path, span, .. } = pattern
            && let Some(error) =
                self.declaration_types
                    .script_access(&self.module_path, path, *span)
        {
            self.result.diagnostics.push(error);
        }
        let data = match pattern {
            Pattern::Binding {
                name,
                mutable: false,
                span,
            } => self.data_pattern(std::slice::from_ref(name), *span),
            Pattern::Path { path, span } => self.data_pattern(path, *span),
            _ => None,
        };
        if let Some(result) = data {
            return match result {
                Ok(expanded) => Some(expanded),
                Err(error) => {
                    self.result.data_diagnostics.push(error.clone());
                    self.result.diagnostics.push(error);
                    None
                }
            };
        }
        match pattern {
            Pattern::Wildcard { .. } | Pattern::Rest { .. } | Pattern::Literal { .. } => {}
            Pattern::At {
                name,
                name_span,
                mutable,
                pattern,
                span,
            } => {
                self.bind_pattern_variable(name, *name_span, *mutable, bound, canonical_or);
                return self
                    .pattern_in_branch(pattern, bound, canonical_or)
                    .map(|inner| Pattern::At {
                        name: name.clone(),
                        name_span: *name_span,
                        mutable: *mutable,
                        pattern: Box::new(inner),
                        span: *span,
                    });
            }
            Pattern::Or { patterns, span } => {
                let outer_bound = bound.clone();
                let mut resolved: Option<Vec<Pattern>> = None;
                let mut branch_maps: Vec<HashMap<String, (Span, SymbolId, bool)>> =
                    Vec::with_capacity(patterns.len());
                let mut canonical: HashMap<String, (Span, SymbolId, bool)> =
                    canonical_or.cloned().unwrap_or_default();
                for (index, alt) in patterns.iter().enumerate() {
                    let mut branch_bound = outer_bound.clone();
                    let active_canonical = if index == 0 && canonical_or.is_none() {
                        None
                    } else {
                        Some(&canonical)
                    };
                    if let Some(alt_resolved) =
                        self.pattern_in_branch(alt, &mut branch_bound, active_canonical)
                    {
                        resolved.get_or_insert_with(|| patterns.clone())[index] = alt_resolved;
                    }
                    // Extract only bindings introduced by this alternative.
                    let local_only: HashMap<String, (Span, SymbolId, bool)> = branch_bound
                        .into_iter()
                        .filter(|(k, _)| !outer_bound.contains_key(k))
                        .collect();
                    for (k, v) in &local_only {
                        canonical.entry(k.clone()).or_insert(*v);
                    }
                    branch_maps.push(local_only);
                }
                let mut all_names: Vec<String> = canonical
                    .keys()
                    .filter(|k| !outer_bound.contains_key(*k))
                    .cloned()
                    .collect();
                all_names.sort();
                for (alt, map) in patterns.iter().zip(&branch_maps) {
                    for name in &all_names {
                        if !map.contains_key(name) {
                            let error = AnalysisDiagnostic::error(
                                format!("variable `{name}` is not bound in all patterns"),
                                alt.span(),
                            );
                            self.result.data_diagnostics.push(error.clone());
                            self.result.diagnostics.push(error);
                        }
                    }
                }
                for (k, v) in canonical {
                    bound.entry(k).or_insert(v);
                }
                return resolved.map(|patterns| Pattern::Or {
                    patterns,
                    span: *span,
                });
            }
            Pattern::Tuple { elements, span } => {
                let mut resolved = None;
                for (index, element) in elements.iter().enumerate() {
                    if let Some(element) = self.pattern_in_branch(element, bound, canonical_or) {
                        resolved.get_or_insert_with(|| elements.clone())[index] = element;
                    }
                }
                return resolved.map(|elements| Pattern::Tuple {
                    elements,
                    span: *span,
                });
            }
            Pattern::Array { elements, span } => {
                let mut resolved = None;
                for (index, element) in elements.iter().enumerate() {
                    if let Some(element) = self.pattern_in_branch(element, bound, canonical_or) {
                        resolved.get_or_insert_with(|| elements.clone())[index] = element;
                    }
                }
                return resolved.map(|elements| Pattern::Array {
                    elements,
                    span: *span,
                });
            }
            Pattern::Path { path, span } => {
                self.pattern_variant_symbols(semantic_path.as_deref().unwrap_or(path), *span, true)
            }
            Pattern::Binding {
                name,
                mutable,
                span,
            } => {
                if !*mutable
                    && self
                        .declaration_types
                        .variant(name, &self.module_path)
                        .is_some()
                {
                    self.variant_symbol_for_path(std::slice::from_ref(name), *span, true);
                } else {
                    self.bind_pattern_variable(name, *span, *mutable, bound, canonical_or);
                }
            }
            Pattern::TupleVariant { path, fields, span } => {
                self.pattern_variant_symbols(
                    semantic_path.as_deref().unwrap_or(path),
                    *span,
                    false,
                );
                let mut resolved = None;
                for (index, field) in fields.iter().enumerate() {
                    if let Some(field) = self.pattern_in_branch(field, bound, canonical_or) {
                        resolved.get_or_insert_with(|| fields.clone())[index] = field;
                    }
                }
                return resolved.map(|fields| Pattern::TupleVariant {
                    path: path.clone(),
                    fields,
                    span: *span,
                });
            }
            Pattern::Record {
                path,
                fields,
                span,
                field_spans,
                has_rest,
            } => {
                let effective_path = semantic_path.as_deref().unwrap_or(path);
                let is_variant = self
                    .declaration_types
                    .variant(&effective_path.join("::"), &self.module_path)
                    .is_some()
                    || effective_path
                        .split_last()
                        .is_some_and(|(variant_name, owner)| {
                            self.enum_variants
                                .contains_key(&(owner.join("::"), variant_name.clone()))
                        });
                if is_variant {
                    self.pattern_variant_symbols(effective_path, *span, false);
                } else if let Some((type_name, prefix)) = path.split_last() {
                    let start = span.start
                        + prefix
                            .iter()
                            .map(|segment| segment.len() + 2)
                            .sum::<usize>();
                    let type_span = Span::in_source(span.source, start, start + type_name.len());
                    if path.len() == 1 {
                        self.reference(type_name, type_span);
                    } else if let Some(export) = imports::path_export(
                        &self.module_exports,
                        &self.declaration_types.packages,
                        &self.module_path,
                        path,
                    ) {
                        self.result.symbols.push(SymbolOccurrence {
                            is_derive_generated: self.inside_derive,
                            external_function: None,
                            name: type_name.clone(),
                            span: type_span,
                            definition_span: export.span,
                            symbol_id: None,
                            definition_id: export.definition_id,
                            kind: export.kind,
                            is_definition: false,
                            inferred_type: export.inferred_type,
                            detail: export.detail,
                            container: Some(SymbolContainer::Module(export.module_path)),
                        });
                    } else if let Some((def_span, kind)) = self
                        .declaration_types
                        .type_path_symbol(&path.join("::"), &self.module_path)
                    {
                        let definition_id = self
                            .declaration_types
                            .identities
                            .definition(def_span)
                            .or_else(|| {
                                self.result
                                    .symbols
                                    .iter()
                                    .find(|symbol| symbol.is_definition && symbol.span == def_span)
                                    .and_then(|symbol| symbol.symbol_id)
                            });
                        self.result.symbols.push(SymbolOccurrence {
                            is_derive_generated: self.inside_derive,
                            external_function: None,
                            name: type_name.clone(),
                            span: type_span,
                            definition_span: Some(def_span),
                            symbol_id: None,
                            definition_id,
                            kind,
                            is_definition: false,
                            inferred_type: None,
                            detail: None,
                            container: None,
                        });
                    }
                }
                let mut resolved = None;
                let owner = effective_path.join("::");
                for (index, ((name, field), name_span)) in
                    fields.iter().zip(field_spans).enumerate()
                {
                    // Shorthand binds a variable at the same token.
                    if field.span() != *name_span {
                        self.record_field_symbol(&owner, name, *name_span);
                    }
                    if let Some(field) = self.pattern_in_branch(field, bound, canonical_or) {
                        resolved.get_or_insert_with(|| fields.clone())[index].1 = field;
                    }
                }
                return resolved.map(|fields| Pattern::Record {
                    field_spans: field_spans.clone(),
                    path: path.clone(),
                    fields,
                    has_rest: *has_rest,
                    span: *span,
                });
            }
        }
        None
    }

    fn bind_pattern_variable(
        &mut self,
        name: &str,
        span: Span,
        mutable: bool,
        bound: &mut HashMap<String, (Span, SymbolId, bool)>,
        canonical_or: Option<&HashMap<String, (Span, SymbolId, bool)>>,
    ) {
        if bound.contains_key(name) {
            let error = AnalysisDiagnostic::error(
                format!("identifier `{name}` is bound more than once in the same pattern"),
                span,
            );
            self.result.data_diagnostics.push(error.clone());
            self.result.diagnostics.push(error);
            return;
        }
        if let Some(&(first_span, first_id, first_mut)) = canonical_or.and_then(|map| map.get(name))
        {
            if first_mut != mutable {
                let error = AnalysisDiagnostic::error(
                    format!(
                        "variable `{name}` is bound with different mutability across pattern alternatives"
                    ),
                    span,
                );
                self.result.data_diagnostics.push(error.clone());
                self.result.diagnostics.push(error);
            }
            self.result.symbols.push(SymbolOccurrence {
                is_derive_generated: self.inside_derive,
                external_function: None,
                name: name.to_owned(),
                span,
                definition_span: Some(first_span),
                symbol_id: None,
                definition_id: Some(first_id),
                kind: SymbolKind::Variable,
                is_definition: false,
                inferred_type: None,
                detail: None,
                container: None,
            });
            bound.insert(name.to_owned(), (first_span, first_id, first_mut));
        } else {
            let id = self.define(name, span, SymbolKind::Variable);
            bound.insert(name.to_owned(), (span, id, mutable));
        }
    }

    fn data_pattern(
        &mut self,
        segments: &[String],
        span: Span,
    ) -> Option<Result<Pattern, AnalysisDiagnostic>> {
        let name = segments.last()?;
        let path = segments.join("::");
        let binding = if segments.len() == 1 {
            self.scopes.iter().rev().find_map(|scope| scope.get(name))
        } else {
            None
        };
        if binding.is_some_and(|binding| binding.kind != SymbolKind::Variable) {
            return None;
        }
        let item = self.declaration_types.data_path(&path, &self.module_path);
        // Block-local imports carry the original declaration identity. A parameter
        // or let with the same spelling hides the module constant in this scope.
        let (canonical, item) = if let Some(binding) = binding {
            item.filter(|(_, item)| Some(item.span) == binding.span)
                .or_else(|| {
                    self.declaration_types
                        .canonical_data(binding.canonical_path.as_deref()?)
                })?
        } else if let Some(private) = self
            .declaration_types
            .inaccessible_data(&path, &self.module_path)
        {
            return Some(Err(AnalysisDiagnostic::error(
                format!("data item `{private}` is private"),
                span,
            )));
        } else {
            item?
        };
        self.result.symbols.push(SymbolOccurrence {
            is_derive_generated: self.inside_derive,
            name: name.clone(),
            span: member_name_span(span, name),
            definition_span: Some(item.span),
            definition_id: self.declaration_types.identities.definition(item.span),
            symbol_id: None,
            external_function: None,
            kind: SymbolKind::Variable,
            is_definition: false,
            inferred_type: Some(item.ty.clone()),
            detail: None,
            container: Some(SymbolContainer::Module(item.owner.join("::"))),
        });
        Some(match (&item.kind, &item.value) {
            (BindingKind::Static(_), _) => Err(AnalysisDiagnostic::error(
                format!("static `{canonical}` cannot be used in a pattern"),
                span,
            )),
            (_, Ok(data)) => Ok(constant_data_to_pattern(data, span)),
            (_, Err(error)) => Err(error.clone()),
        })
    }
}

fn constant_data_to_pattern(data: &ConstantData, span: Span) -> Pattern {
    match data {
        ConstantData::Scalar(value) => Pattern::Literal {
            value: value.to_literal(),
            span,
        },
        ConstantData::Tuple(elements) => {
            if elements.is_empty() {
                Pattern::Literal {
                    value: crate::ast::Literal::Unit,
                    span,
                }
            } else {
                Pattern::Tuple {
                    elements: elements
                        .iter()
                        .map(|element| constant_data_to_pattern(element, span))
                        .collect(),
                    span,
                }
            }
        }
        ConstantData::Array(elements) => Pattern::Array {
            elements: elements
                .iter()
                .map(|element| constant_data_to_pattern(element, span))
                .collect(),
            span,
        },
    }
}
