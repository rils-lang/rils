//! Pattern bindings use concrete fields and preserve lexical references.

use super::*;

impl Inferencer<'_> {
    pub(super) fn pattern(
        &mut self,
        pattern: &Pattern,
        expected: &Type,
        borrowed: Option<bool>,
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
                scalar_types,
            );
            return;
        }
        match pattern {
            Pattern::Binding { name, span } => {
                if self
                    .declaration_types
                    .variant(name, &self.module_path)
                    .is_some()
                {
                    return;
                }
                self.define_binding(
                    name,
                    *span,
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
                self.track_inferred_binding(name, *span, *span, None);
                self.hint_sites.push(HintSite::Binding(*span));
            }
            Pattern::Tuple { elements, span } => match expected {
                Type::Tuple(types) => {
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
                            scalar_types,
                        );
                    }
                }
                Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. } => {
                    for element in elements {
                        self.pattern(element, &Type::Unknown, borrowed, scalar_types);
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
                        self.pattern(element, &Type::Unknown, borrowed, scalar_types);
                    }
                }
            },
            Pattern::Array { elements, span } => match expected {
                Type::Array { element, length } => {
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
                        self.pattern(child, element, borrowed, scalar_types);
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
                        self.pattern(child, &Type::Unknown, borrowed, scalar_types);
                    }
                }
                Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. } => {
                    for child in elements {
                        self.pattern(child, &Type::Unknown, borrowed, scalar_types);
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
                        self.pattern(child, &Type::Unknown, borrowed, scalar_types);
                    }
                }
            },
            Pattern::TupleVariant { path, fields, .. } => {
                let payload = self
                    .pattern_variant_fields(path, expected)
                    .unwrap_or_default();
                for (index, field) in fields.iter().enumerate() {
                    self.pattern(
                        field,
                        payload.get(&index.to_string()).unwrap_or(&Type::Unknown),
                        borrowed,
                        scalar_types,
                    );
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
            Pattern::Wildcard { .. } | Pattern::Path { .. } => {}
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
