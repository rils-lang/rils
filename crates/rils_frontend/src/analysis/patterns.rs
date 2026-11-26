//! Resolve pattern names while their lexical and module scopes are both available.
use super::*;
use crate::{
    ast::{BindingKind, Literal},
    constant_data::ConstantData,
};

impl Analyzer {
    pub(super) fn pattern(&mut self, pattern: &Pattern) -> Option<Pattern> {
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
            Pattern::Binding { name, span } => self.data_pattern(std::slice::from_ref(name), *span),
            Pattern::Path { path, span } => self.data_pattern(path, *span),
            _ => None,
        };
        if let Some(result) = data {
            return match result {
                Ok(literal) => Some(Pattern::Literal {
                    value: literal,
                    span: pattern.span(),
                }),
                Err(error) => {
                    self.result.data_diagnostics.push(error.clone());
                    self.result.diagnostics.push(error);
                    None
                }
            };
        }
        match pattern {
            Pattern::Wildcard { .. } | Pattern::Literal { .. } => {}
            Pattern::Path { path, span } => {
                self.pattern_variant_symbols(semantic_path.as_deref().unwrap_or(path), *span, true)
            }
            Pattern::Binding { name, span } => {
                if self
                    .declaration_types
                    .variant(name, &self.module_path)
                    .is_some()
                {
                    self.variant_symbol_for_path(std::slice::from_ref(name), *span, true);
                } else {
                    self.define(name, *span, SymbolKind::Variable);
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
                    if let Some(field) = self.pattern(field) {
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
            } => {
                self.pattern_variant_symbols(
                    semantic_path.as_deref().unwrap_or(path),
                    *span,
                    false,
                );
                let mut resolved = None;
                let owner = semantic_path.as_deref().unwrap_or(path).join("::");
                for (index, ((name, field), name_span)) in
                    fields.iter().zip(field_spans).enumerate()
                {
                    // Shorthand binds a variable at the same token.
                    if field.span() != *name_span {
                        self.record_field_symbol(&owner, name, *name_span);
                    }
                    if let Some(field) = self.pattern(field) {
                        resolved.get_or_insert_with(|| fields.clone())[index].1 = field;
                    }
                }
                return resolved.map(|fields| Pattern::Record {
                    field_spans: field_spans.clone(),
                    path: path.clone(),
                    fields,
                    span: *span,
                });
            }
        }
        None
    }

    fn data_pattern(
        &mut self,
        segments: &[String],
        span: Span,
    ) -> Option<Result<Literal, AnalysisDiagnostic>> {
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
            (_, Ok(ConstantData::Scalar(value))) => Ok(value.to_literal()),
            (_, Ok(_)) => Err(AnalysisDiagnostic::error(
                format!(
                    "constant pattern `{canonical}` requires a scalar, found `{}`",
                    item.ty
                ),
                span,
            )),
            (_, Err(error)) => Err(error.clone()),
        })
    }
}
