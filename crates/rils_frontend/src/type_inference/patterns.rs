//! Pattern bindings use concrete fields and preserve lexical references.

use super::*;
use crate::semantic::split_rest;

impl Inferencer<'_> {
    pub(super) fn pattern(
        &mut self,
        pattern: &Pattern,
        expected: &Type,
        borrowed: Option<bool>,
        emit_hints: bool,
        scalar_types: &mut Vec<Type>,
    ) {
        // Structural and literal patterns inspect the referent. A binding keeps
        // its lexical reference, including references carried by a generic field.
        let resolved = self.resolve_numeric_type(expected, false);
        let expected = &resolved;
        if let Type::Reference { mutable, inner } = expected
            && matches!(
                pattern,
                Pattern::Tuple { .. }
                    | Pattern::Array { .. }
                    | Pattern::TupleVariant { .. }
                    | Pattern::Record { .. }
                    | Pattern::Literal { .. }
            )
        {
            self.pattern(
                pattern,
                inner,
                Some(*mutable && borrowed.unwrap_or(true)),
                emit_hints,
                scalar_types,
            );
            return;
        }
        match pattern {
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
                    return;
                }
                self.define_pattern_binding(name, *span, expected, borrowed, emit_hints);
            }
            Pattern::At {
                name,
                name_span,
                pattern,
                ..
            } => {
                self.define_pattern_binding(name, *name_span, expected, borrowed, emit_hints);
                self.pattern(pattern, expected, borrowed, emit_hints, scalar_types);
            }
            Pattern::Or { patterns, .. } => {
                let outer_scope = self.scopes.last().cloned().unwrap_or_default();
                let mut unified: HashMap<String, (Span, Type)> = HashMap::new();
                let mut all_spans: Vec<(String, Span)> = Vec::new();
                for alt in patterns {
                    if let Some(scope) = self.scopes.last_mut() {
                        *scope = outer_scope.clone();
                    }
                    let before_bindings = self.result.binding_types.len();
                    let _ = before_bindings;
                    let mut branch_spans = HashMap::new();
                    collect_pattern_binding_spans(
                        alt,
                        &self.declaration_types,
                        &self.module_path,
                        &mut branch_spans,
                    );
                    self.pattern(alt, expected, borrowed, emit_hints, scalar_types);
                    let branch_scope = self.scopes.last().cloned().unwrap_or_default();
                    for (name, span) in branch_spans {
                        all_spans.push((name.clone(), span));
                        let Some(binding) = branch_scope.get(&name) else {
                            continue;
                        };
                        let branch_ty = self.resolve_numeric_type(&binding.ty, false);
                        if let Some((_, prev_ty)) = unified.get(&name) {
                            let prev_resolved = self.resolve_numeric_type(prev_ty, false);
                            self.unify(&prev_resolved, &branch_ty);
                            let left = self.resolve_numeric_type(&prev_resolved, false);
                            let right = self.resolve_numeric_type(&branch_ty, false);
                            if left != Type::Unknown
                                && right != Type::Unknown
                                && !matches!(left, Type::Variable(_) | Type::BoundVariable { .. })
                                && !matches!(right, Type::Variable(_) | Type::BoundVariable { .. })
                                && left != right
                            {
                                self.result.pattern_diagnostics.push(
                                    crate::analysis::AnalysisDiagnostic::error(
                                        format!(
                                            "variable `{name}` has inconsistent types across pattern alternatives: `{left}` vs `{right}`"
                                        ),
                                        span,
                                    ),
                                );
                            }
                        } else {
                            unified.insert(name, (span, branch_ty));
                        }
                    }
                }
                if let Some(scope) = self.scopes.last_mut() {
                    *scope = outer_scope;
                }
                for (name, (first_span, ty)) in &unified {
                    let resolved_ty = self.resolve_numeric_type(ty, false);
                    self.define_binding(
                        name,
                        *first_span,
                        Binding {
                            constructor: None,
                            ty: resolved_ty,
                        },
                    );
                }
                for (name, span) in all_spans {
                    if let Some((_, ty)) = unified.get(&name) {
                        let resolved_ty = self.resolve_numeric_type(ty, false);
                        self.result.binding_types.insert(span, resolved_ty);
                        self.track_inferred_binding(&name, span, span, None);
                    }
                }
            }
            Pattern::Tuple { elements, span } => match expected {
                Type::Tuple(types) => {
                    let (prefix, suffix, has_rest) = split_rest(elements);
                    if has_rest {
                        if prefix.len() + suffix.len() > types.len() {
                            self.result.pattern_diagnostics.push(
                                crate::analysis::AnalysisDiagnostic::error(
                                    format!(
                                        "tuple pattern has at least {} elements, expected {}",
                                        prefix.len() + suffix.len(),
                                        types.len()
                                    ),
                                    *span,
                                ),
                            );
                        }
                        for (index, element) in prefix.iter().enumerate() {
                            self.pattern(
                                element,
                                types.get(index).unwrap_or(&Type::Unknown),
                                borrowed,
                                emit_hints,
                                scalar_types,
                            );
                        }
                        let suffix_start = types.len().saturating_sub(suffix.len());
                        for (offset, element) in suffix.iter().enumerate() {
                            self.pattern(
                                element,
                                types.get(suffix_start + offset).unwrap_or(&Type::Unknown),
                                borrowed,
                                emit_hints,
                                scalar_types,
                            );
                        }
                    } else {
                        if elements.len() != types.len() {
                            self.result.pattern_diagnostics.push(
                                crate::analysis::AnalysisDiagnostic::error(
                                    format!(
                                        "tuple pattern has {} elements, expected {}",
                                        elements.len(),
                                        types.len()
                                    ),
                                    *span,
                                ),
                            );
                        }
                        for (index, element) in elements.iter().enumerate() {
                            self.pattern(
                                element,
                                types.get(index).unwrap_or(&Type::Unknown),
                                borrowed,
                                emit_hints,
                                scalar_types,
                            );
                        }
                    }
                }
                Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. } => {
                    for element in elements {
                        self.pattern(element, &Type::Unknown, borrowed, emit_hints, scalar_types);
                    }
                }
                other => {
                    self.result.pattern_diagnostics.push(
                        crate::analysis::AnalysisDiagnostic::error(
                            format!("tuple pattern cannot match value of type `{other}`"),
                            *span,
                        ),
                    );
                    for element in elements {
                        self.pattern(element, &Type::Unknown, borrowed, emit_hints, scalar_types);
                    }
                }
            },
            Pattern::Array { elements, span } => match expected {
                Type::Array { element, length } => {
                    let (prefix, suffix, has_rest) = split_rest(elements);
                    if has_rest {
                        if prefix.len() + suffix.len() > *length {
                            self.result.pattern_diagnostics.push(
                                crate::analysis::AnalysisDiagnostic::error(
                                    format!(
                                        "array pattern has at least {} elements, expected {}",
                                        prefix.len() + suffix.len(),
                                        length
                                    ),
                                    *span,
                                ),
                            );
                        }
                        for child in prefix.iter().chain(suffix) {
                            self.pattern(child, element, borrowed, emit_hints, scalar_types);
                        }
                    } else {
                        if elements.len() != *length {
                            self.result.pattern_diagnostics.push(
                                crate::analysis::AnalysisDiagnostic::error(
                                    format!(
                                        "array pattern has {} elements, expected {}",
                                        elements.len(),
                                        length
                                    ),
                                    *span,
                                ),
                            );
                        }
                        for child in elements {
                            self.pattern(child, element, borrowed, emit_hints, scalar_types);
                        }
                    }
                }
                Type::Slice(_) => {
                    self.result.pattern_diagnostics.push(
                        crate::analysis::AnalysisDiagnostic::error(
                            format!(
                                "array pattern requires a fixed-size array, found `{expected}`"
                            ),
                            *span,
                        ),
                    );
                    for child in elements {
                        self.pattern(child, &Type::Unknown, borrowed, emit_hints, scalar_types);
                    }
                }
                Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. } => {
                    for child in elements {
                        self.pattern(child, &Type::Unknown, borrowed, emit_hints, scalar_types);
                    }
                }
                other => {
                    self.result.pattern_diagnostics.push(
                        crate::analysis::AnalysisDiagnostic::error(
                            format!("array pattern cannot match value of type `{other}`"),
                            *span,
                        ),
                    );
                    for child in elements {
                        self.pattern(child, &Type::Unknown, borrowed, emit_hints, scalar_types);
                    }
                }
            },
            Pattern::TupleVariant { path, fields, .. } => {
                let payload = self
                    .pattern_variant_fields(path, expected)
                    .unwrap_or_default();
                let (prefix, suffix, has_rest) = split_rest(fields);
                for (index, field) in prefix.iter().enumerate() {
                    self.pattern(
                        field,
                        payload.get(&index.to_string()).unwrap_or(&Type::Unknown),
                        borrowed,
                        emit_hints,
                        scalar_types,
                    );
                }
                if has_rest {
                    let arity = payload.len();
                    let suffix_start = arity.saturating_sub(suffix.len());
                    for (offset, field) in suffix.iter().enumerate() {
                        self.pattern(
                            field,
                            payload
                                .get(&(suffix_start + offset).to_string())
                                .unwrap_or(&Type::Unknown),
                            borrowed,
                            emit_hints,
                            scalar_types,
                        );
                    }
                }
            }
            Pattern::Record { path, fields, .. } => {
                let payload = self
                    .pattern_variant_fields(path, expected)
                    .unwrap_or_else(|| {
                        self.declaration_types
                            .inline_layouts()
                            .instantiated_fields(expected)
                            .into_iter()
                            .collect()
                    });
                for (name, field) in fields {
                    self.pattern(
                        field,
                        payload.get(name).unwrap_or(&Type::Unknown),
                        borrowed,
                        emit_hints,
                        scalar_types,
                    );
                }
            }
            Pattern::Literal { value, .. } => {
                if matches!(
                    expected,
                    Type::IntegerInference(_) | Type::FloatInference(_)
                ) && let Some(scalar) = crate::constant_data::Scalar::from_literal(value)
                {
                    self.unify(expected, &scalar.ty());
                }
                scalar_types.push(expected.clone());
            }
            Pattern::Wildcard { .. } | Pattern::Rest { .. } | Pattern::Path { .. } => {}
        }
    }

    fn define_pattern_binding(
        &mut self,
        name: &str,
        span: Span,
        expected: &Type,
        borrowed: Option<bool>,
        emit_hints: bool,
    ) {
        self.define_binding(
            name,
            span,
            Binding {
                constructor: None,
                ty: if let Some(mutable) = borrowed {
                    Type::Reference {
                        mutable,
                        inner: Box::new(expected.clone()),
                    }
                } else {
                    expected.clone()
                },
            },
        );
        self.track_inferred_binding(name, span, span, None);
        if emit_hints && !name.starts_with("#rils_") {
            self.hint_sites.push(HintSite::Binding(span));
        }
    }

    fn pattern_variant_fields(
        &self,
        path: &[String],
        expected: &Type,
    ) -> Option<HashMap<String, Type>> {
        if let Some(fields) =
            self.declaration_types
                .variant_fields(&path.join("::"), &self.module_path, expected)
        {
            return Some(fields);
        }
        let canonical = self
            .declaration_types
            .variant_path(&path.join("::"), &self.module_path);
        let path = canonical.as_deref().unwrap_or(path);
        let variant = path.last()?;
        let Type::Named { name, arguments } = expected else {
            return None;
        };
        let definition = self.types.get(name)?;
        let substitutions = definition
            .generic_parameters
            .iter()
            .cloned()
            .zip(arguments.iter().cloned())
            .collect();
        Some(match definition.variants.get(variant)? {
            VariantDefinition::Unit => HashMap::new(),
            VariantDefinition::Tuple(fields) => fields
                .iter()
                .enumerate()
                .map(|(i, ty)| (i.to_string(), ty.substitute(&substitutions)))
                .collect(),
            VariantDefinition::Record(fields) => fields
                .iter()
                .map(|(name, ty)| (name.clone(), ty.substitute(&substitutions)))
                .collect(),
        })
    }
}

pub(super) fn collect_pattern_binding_spans(
    pattern: &Pattern,
    declarations: &crate::semantic::DeclarationTypeResolver,
    module_path: &[String],
    out: &mut HashMap<String, Span>,
) {
    match pattern {
        Pattern::Binding {
            name,
            mutable,
            span,
        } => {
            if *mutable || declarations.variant(name, module_path).is_none() {
                out.entry(name.clone()).or_insert(*span);
            }
        }
        Pattern::At {
            name,
            name_span,
            pattern,
            ..
        } => {
            out.entry(name.clone()).or_insert(*name_span);
            collect_pattern_binding_spans(pattern, declarations, module_path, out);
        }
        Pattern::Or { patterns, .. } => {
            if let Some(first) = patterns.first() {
                collect_pattern_binding_spans(first, declarations, module_path, out);
            }
        }
        Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
            for element in elements {
                collect_pattern_binding_spans(element, declarations, module_path, out);
            }
        }
        Pattern::TupleVariant { fields, .. } => {
            for field in fields {
                collect_pattern_binding_spans(field, declarations, module_path, out);
            }
        }
        Pattern::Record { fields, .. } => {
            for (_, field) in fields {
                collect_pattern_binding_spans(field, declarations, module_path, out);
            }
        }
        Pattern::Wildcard { .. }
        | Pattern::Rest { .. }
        | Pattern::Literal { .. }
        | Pattern::Path { .. } => {}
    }
}
