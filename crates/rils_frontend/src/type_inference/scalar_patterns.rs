//! Finish literal patterns after numeric inference has seen the whole body.
use super::*;
use crate::{PatternId, analysis::AnalysisDiagnostic};

pub(super) struct PendingPattern {
    id: PatternId,
    pattern: Pattern,
    // The pattern binder records one expected type per literal, in field order.
    scalar_types: Vec<Type>,
}

impl Inferencer<'_> {
    pub(super) fn pattern_destructures_ref(&self, pattern: &Pattern) -> bool {
        if let Some(exec) = self
            .pattern_ids
            .get(pattern)
            .and_then(|id| self.patterns.executable_pattern(id))
        {
            !matches!(exec, crate::semantic::ResolvedPattern::Binding(_))
        } else {
            let resolved = self.patterns.resolved_pattern(&self.pattern_ids, pattern);
            !matches!(
                resolved,
                Pattern::Binding {
                    name,
                    mutable: false,
                    ..
                } if name != "None"
            ) && !matches!(resolved, Pattern::Binding { mutable: true, .. })
        }
    }

    pub(super) fn maybe_record_pattern_reborrow(
        &mut self,
        scrutinee: &Expr,
        pattern: &Pattern,
        resolved_type: &Type,
    ) {
        if matches!(resolved_type, Type::Reference { mutable: true, .. })
            && self.pattern_destructures_ref(pattern)
        {
            self.record_implicit_reborrow(scrutinee, resolved_type);
        }
    }

    pub(super) fn push_pattern_hint_sites(&mut self, pattern: &Pattern) {
        let resolved = self.patterns.resolved_pattern(&self.pattern_ids, pattern);
        let mut spans = HashMap::new();
        super::patterns::collect_pattern_binding_spans(
            resolved,
            &self.declaration_types,
            &self.module_path,
            &mut spans,
        );
        let mut ordered = spans.into_values().collect::<Vec<_>>();
        ordered.sort_by_key(|span| (span.source, span.start, span.end));
        for span in ordered {
            self.hint_sites.push(HintSite::Binding(span));
        }
    }

    pub(super) fn infer_pattern(&mut self, pattern: &Pattern, matched: &Type) {
        let id = self.pattern_ids.id(pattern);
        let pattern = self.patterns.resolved_pattern(&self.pattern_ids, pattern);
        let (expected, borrowed) = match matched {
            Type::Reference { mutable, inner } => (inner.as_ref(), Some(*mutable)),
            ty => (ty, None),
        };
        let mut scalar_types = Vec::new();
        self.pattern(pattern, expected, borrowed, &mut scalar_types);
        if !scalar_types.is_empty() {
            self.pending_patterns.push(PendingPattern {
                id,
                pattern: pattern.clone(),
                scalar_types,
            });
        }
    }

    pub(super) fn finish_scalar_patterns(&mut self) {
        for PendingPattern {
            id,
            mut pattern,
            scalar_types,
        } in std::mem::take(&mut self.pending_patterns)
        {
            let mut types = scalar_types.into_iter();
            let mut changed = false;
            visit_literals(&mut pattern, &mut |value, span| {
                let expected =
                    self.resolve_type(&types.next().expect("one type per pattern literal"));
                match crate::concretize_numeric_literal(value, Some(&expected), span) {
                    Ok(concrete) => {
                        let actual = literal_type(
                            &concrete,
                            ExprId {
                                source: id.source,
                                local: id.local,
                            },
                        );
                        let compatible = expected == Type::Unknown
                            || actual == expected
                            || (actual == Type::str_ref() && expected == Type::Str);
                        if !compatible {
                            self.result
                                .pattern_diagnostics
                                .push(AnalysisDiagnostic::error(
                                    format!("pattern has type `{actual}`, expected `{expected}`"),
                                    span,
                                ));
                        }
                        if matches!(value, Literal::Integer(_) | Literal::Float(_)) {
                            *value = concrete;
                            changed = true;
                        }
                    }
                    Err(error) => self
                        .result
                        .pattern_diagnostics
                        .push(AnalysisDiagnostic::error(error.message, span)),
                }
            });
            debug_assert!(types.next().is_none());
            if changed {
                self.result.resolved_patterns.insert(id, pattern.into());
            }
        }
    }
}

fn visit_literals(pattern: &mut Pattern, visit: &mut impl FnMut(&mut Literal, Span)) {
    match pattern {
        Pattern::Literal { value, span } => visit(value, *span),
        Pattern::At { pattern, .. } => visit_literals(pattern, visit),
        Pattern::Or { patterns, .. } => {
            for alt in patterns {
                visit_literals(alt, visit);
            }
        }
        Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
            for element in elements {
                visit_literals(element, visit);
            }
        }
        Pattern::TupleVariant { fields, .. } => {
            for field in fields {
                visit_literals(field, visit);
            }
        }
        Pattern::Record { fields, .. } => {
            for (_, field) in fields {
                visit_literals(field, visit);
            }
        }
        Pattern::Wildcard { .. }
        | Pattern::Rest { .. }
        | Pattern::Binding { .. }
        | Pattern::Path { .. } => {}
    }
}
