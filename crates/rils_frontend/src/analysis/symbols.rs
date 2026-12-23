use super::*;

impl Analyzer {
    pub(super) fn define(&mut self, name: &str, span: Span, kind: SymbolKind) -> SymbolId {
        self.define_inner(name, span, kind, false)
    }

    pub(super) fn define_local_binding(&mut self, name: &str, span: Span) -> SymbolId {
        let shadows_local = self
            .scopes
            .last()
            .and_then(|scope| scope.get(name))
            .is_some_and(|existing| {
                existing.kind == SymbolKind::Parameter
                    || (existing.kind == SymbolKind::Variable
                        && existing.canonical_path.is_none()
                        && existing.external_function.is_none()
                        && !self
                            .declaration_types
                            .data_path(name, &self.module_path)
                            .is_some_and(|(_, item)| Some(item.span) == existing.span))
            });
        self.define_inner(name, span, SymbolKind::Variable, shadows_local)
    }

    fn define_inner(
        &mut self,
        name: &str,
        span: Span,
        kind: SymbolKind,
        allow_shadow: bool,
    ) -> SymbolId {
        let merges_host_module = kind == SymbolKind::Module
            && self
                .scopes
                .last()
                .and_then(|scope| scope.get(name))
                .is_some_and(|definition| {
                    definition.kind == SymbolKind::Module && definition.span.is_none()
                });
        // Prelude bindings live in the enclosing fallback scope. Only actual
        // declarations in this scope participate in duplicate checks.
        if !allow_shadow
            && !merges_host_module
            && !name.starts_with("#rils_")
            && self
                .scopes
                .last()
                .is_some_and(|scope| scope.contains_key(name))
        {
            self.result.diagnostics.push(AnalysisDiagnostic::error(
                format!("`{name}` is already defined in this scope"),
                span,
            ));
        }
        let id = self.definition_only(name, span, kind);
        let is_synthetic = span.start == span.end || name.starts_with("#rils_");
        self.scopes.last_mut().expect("scope exists").insert(
            name.into(),
            Definition {
                canonical_path: None,
                external_function: None,
                span: (!is_synthetic).then_some(span),
                id: (!is_synthetic).then_some(id),
                kind,
                container: None,
            },
        );
        id
    }

    pub(super) fn definition_only(&mut self, name: &str, span: Span, kind: SymbolKind) -> SymbolId {
        let source = if span.source == SourceId::UNKNOWN {
            self.source_id
        } else {
            span.source
        };
        let id = self
            .declaration_types
            .identities
            .definition(span)
            .filter(|_| !self.inside_derive)
            .unwrap_or_else(|| {
                let next_symbol = self.next_symbol.entry(source).or_insert(1);
                assert!(
                    *next_symbol < crate::database::identities::PERSISTENT_ID_BIT,
                    "symbol id overflow"
                );
                let id = SymbolId {
                    source,
                    local: *next_symbol,
                };
                *next_symbol = next_symbol.checked_add(1).expect("symbol id overflow");
                id
            });
        if !name.starts_with("#rils_") {
            self.result.symbols.push(SymbolOccurrence {
                is_derive_generated: self.inside_derive,
                external_function: None,
                name: name.into(),
                span,
                definition_span: Some(span),
                symbol_id: Some(id),
                definition_id: Some(id),
                kind,
                is_definition: true,
                inferred_type: None,
                detail: None,
                container: None,
            });
        }
        id
    }

    pub(super) fn private_let_error(&mut self, path: &str, span: Span) {
        let error = AnalysisDiagnostic::error(
            format!("module binding `{path}` is private to its defining module"),
            span,
        );
        self.result.visibility_diagnostics.push(error.clone());
        self.result.diagnostics.push(error);
    }

    pub(super) fn resolution_error(&mut self, message: String, span: Span) {
        let error = AnalysisDiagnostic::error(message, span);
        self.result.checked_type_diagnostics.push(error.clone());
        self.result.diagnostics.push(error);
    }

    pub(super) fn reference(&mut self, name: &str, span: Span) {
        if name.starts_with("#rils_") {
            return;
        }
        let binding = self
            .scopes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(depth, scope)| scope.get(name).map(|definition| (depth, definition)));
        if binding.is_none_or(|(depth, _)| depth < self.module_scope_start) {
            if self
                .declaration_types
                .data_path(name, &self.module_path)
                .is_none()
                && binding.is_some_and(|(_, definition)| {
                    matches!(
                        definition.kind,
                        SymbolKind::Variable | SymbolKind::Parameter
                    )
                })
            {
                self.private_let_error(name, span);
                return;
            }
            if let Some(path) = self.declaration_types.inaccessible_module_let(
                name,
                &self.module_path,
                &self.module_path,
            ) {
                self.private_let_error(&path, span);
                return;
            }
        }
        if let Some((_, definition)) = binding {
            let definition = definition.clone();
            let native_trait = definition.native_trait_type();
            let export = self
                .export_lookup
                .get_for_definition(definition.span, definition.external_function.as_ref());
            self.result.symbols.push(SymbolOccurrence {
                is_derive_generated: self.inside_derive,
                external_function: definition.external_function,
                name: name.into(),
                span,
                definition_span: definition.span,
                symbol_id: None,
                definition_id: definition.id,
                kind: definition.kind,
                is_definition: false,
                inferred_type: export
                    .and_then(|export| export.inferred_type.clone())
                    .or(native_trait),
                detail: export.and_then(|export| export.detail.clone()),
                container: definition.container,
            });
        } else {
            if let Some(ty) = self
                .declaration_types
                .session_binding_type(name, &self.module_path)
            {
                self.result.symbols.push(SymbolOccurrence {
                    is_derive_generated: self.inside_derive,
                    external_function: None,
                    name: name.into(),
                    span,
                    definition_span: None,
                    symbol_id: None,
                    definition_id: None,
                    kind: SymbolKind::Variable,
                    is_definition: false,
                    inferred_type: Some(ty.clone()),
                    detail: None,
                    container: None,
                });
                return;
            }
            if let Some((target, kind)) = self
                .declaration_types
                .type_path_symbol(name, &self.module_path)
            {
                self.result.symbols.push(SymbolOccurrence {
                    is_derive_generated: self.inside_derive,
                    external_function: None,
                    name: name.into(),
                    span,
                    definition_span: Some(target),
                    symbol_id: None,
                    definition_id: self.declaration_types.identities.definition(target),
                    kind,
                    is_definition: false,
                    inferred_type: None,
                    detail: None,
                    container: None,
                });
                return;
            }
            self.resolution_error(format!("undefined name `{name}`"), span);
        }
    }

    pub(super) fn member_symbol(&mut self, name: &str, span: Span, kind: SymbolKind) {
        self.result.symbols.push(SymbolOccurrence {
            is_derive_generated: self.inside_derive,
            external_function: None,
            name: name.into(),
            span: member_name_span(span, name),
            definition_span: None,
            symbol_id: None,
            definition_id: None,
            kind,
            is_definition: false,
            inferred_type: None,
            detail: None,
            container: None,
        });
    }

    pub(super) fn variant_symbol_for_path(
        &mut self,
        path: &[String],
        symbol_span: Span,
        path_ends_at_variant: bool,
    ) {
        let Some((variant_name, owner_segments)) = path.split_last() else {
            return;
        };
        if let Some(export) = self
            .declaration_types
            .variant(&path.join("::"), &self.module_path)
            .cloned()
        {
            let start = if path_ends_at_variant {
                symbol_span.end.saturating_sub(variant_name.len())
            } else {
                symbol_span.start
                    + owner_segments
                        .iter()
                        .map(|segment| segment.len() + 2)
                        .sum::<usize>()
            };
            self.result.symbols.push(SymbolOccurrence {
                is_derive_generated: self.inside_derive,
                external_function: None,
                name: variant_name.clone(),
                span: Span::in_source(symbol_span.source, start, start + variant_name.len()),
                definition_span: export.span,
                symbol_id: None,
                definition_id: export.definition_id,
                kind: SymbolKind::Variant,
                is_definition: false,
                inferred_type: export.inferred_type,
                detail: export.detail,
                container: Some(SymbolContainer::Type(export.module_path)),
            });
            return;
        }
        let enum_name = owner_segments.join("::");
        let Some(variant) = self
            .enum_variants
            .get(&(enum_name, variant_name.clone()))
            .cloned()
        else {
            return;
        };
        let variant_span = if path_ends_at_variant {
            Span::in_source(
                symbol_span.source,
                symbol_span.end.saturating_sub(variant_name.len()),
                symbol_span.end,
            )
        } else {
            let start = symbol_span.start
                + path[..path.len() - 1]
                    .iter()
                    .map(|segment| segment.len() + 2)
                    .sum::<usize>();
            Span::in_source(symbol_span.source, start, start + variant_name.len())
        };
        self.result.symbols.push(SymbolOccurrence {
            is_derive_generated: self.inside_derive,
            external_function: None,
            name: variant_name.clone(),
            span: variant_span,
            definition_span: variant.span,
            symbol_id: None,
            definition_id: None,
            kind: SymbolKind::Variant,
            is_definition: false,
            inferred_type: None,
            detail: Some(variant.detail),
            container: Some(SymbolContainer::Type(variant.owner)),
        });
    }

    pub(super) fn pattern_variant_symbols(
        &mut self,
        path: &[String],
        symbol_span: Span,
        path_ends_at_variant: bool,
    ) {
        if path.len() >= 2 {
            let type_index = path.len() - 2;
            let type_name = &path[type_index];
            let type_span = if path_ends_at_variant {
                source_path_segment_span(path, type_index, symbol_span)
            } else {
                let start = symbol_span.start
                    + path[..type_index]
                        .iter()
                        .map(|segment| segment.len() + 2)
                        .sum::<usize>();
                Span::in_source(symbol_span.source, start, start + type_name.len())
            };
            if path.len() == 2 {
                self.reference(type_name, type_span);
            } else {
                self.result.symbols.push(SymbolOccurrence {
                    is_derive_generated: self.inside_derive,
                    external_function: None,
                    name: type_name.clone(),
                    span: type_span,
                    definition_span: None,
                    symbol_id: None,
                    definition_id: None,
                    kind: SymbolKind::Type,
                    is_definition: false,
                    inferred_type: Some(Type::named(path[..path.len() - 1].join("::"))),
                    detail: None,
                    container: None,
                });
            }
        }
        self.variant_symbol_for_path(path, symbol_span, path_ends_at_variant);
    }
}
