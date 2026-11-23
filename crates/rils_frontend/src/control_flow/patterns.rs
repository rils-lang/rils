//! Match coverage follows resolved variants, including imported unit variants.
use super::*;
use crate::analysis::ExternalModuleExport;

fn variant_name(variant: &ExternalModuleExport) -> &str {
    variant
        .canonical_path
        .rsplit("::")
        .next()
        .expect("variant name")
}

impl Checker<'_> {
    pub(super) fn is_irrefutable(&self, pattern: &Pattern) -> bool {
        match pattern {
            Pattern::Wildcard { .. } => true,
            Pattern::Binding { name, .. } => {
                self.declarations.variant(name, &self.module).is_none()
            }
            _ => false,
        }
    }

    fn pattern_variant(&self, pattern: &Pattern) -> Option<&ExternalModuleExport> {
        let name = match pattern {
            Pattern::Binding { name, .. } => name.clone(),
            Pattern::Path { path, .. }
            | Pattern::TupleVariant { path, .. }
            | Pattern::Record { path, .. } => path.join("::"),
            _ => return None,
        };
        self.declarations.variant(&name, &self.module)
    }

    pub(super) fn match_domain(&self, ty: &Type, depth: usize) -> Option<Vec<String>> {
        if matches!(ty, Type::Bool) {
            return Some(vec!["true".into(), "false".into()]);
        }
        // Recursive payloads have no finite domain. Keep the outer variant and
        // require an irrefutable payload instead of expanding without a bound.
        if depth > 16 {
            return None;
        }
        let variants = self.declarations.enum_variants(ty);
        if variants.is_empty() {
            return match ty {
                Type::Named { name, .. } => self.enums.get(name).cloned(),
                _ => None,
            };
        }
        let mut domain = Vec::new();
        for variant in variants {
            let name = variant_name(variant);
            let fields = self.declarations.resolved_variant_fields(variant, ty)?;
            if fields.len() == 1
                && let Some(inner) = fields.get("0")
            {
                domain.extend(self.variant_domain(name, inner, depth + 1));
            } else {
                domain.push(name.into());
            }
            if domain.len() > 256 {
                return None;
            }
        }
        Some(domain)
    }

    fn variant_domain(&self, name: &str, inner: &Type, depth: usize) -> Vec<String> {
        self.match_domain(inner, depth).map_or_else(
            || vec![name.into()],
            |domain| {
                domain
                    .into_iter()
                    .map(|key| format!("{name}({key})"))
                    .collect()
            },
        )
    }

    pub(super) fn pattern_coverage(&self, pattern: &Pattern, ty: &Type) -> Vec<String> {
        if let Pattern::Literal { value, .. } = pattern {
            if let Literal::Bool(value) = value
                && matches!(ty, Type::Bool)
            {
                return vec![value.to_string()];
            }
            return literal_key(value).into_iter().collect();
        }
        if let Some(variant) = self.pattern_variant(pattern) {
            let Some(fields) = self.declarations.resolved_variant_fields(variant, ty) else {
                return Vec::new();
            };
            let name = variant_name(variant);
            return match pattern {
                Pattern::Binding { .. } | Pattern::Path { .. } if fields.is_empty() => {
                    vec![name.into()]
                }
                Pattern::TupleVariant {
                    fields: patterns, ..
                } if patterns.len() == fields.len() => {
                    if let [inner] = patterns.as_slice()
                        && let Some(inner_type) = fields.get("0")
                    {
                        if self.is_irrefutable(inner) {
                            return self.variant_domain(name, inner_type, 1);
                        }
                        return self
                            .pattern_coverage(inner, inner_type)
                            .into_iter()
                            .map(|key| format!("{name}({key})"))
                            .collect();
                    }
                    if patterns.iter().all(|pattern| self.is_irrefutable(pattern)) {
                        vec![name.into()]
                    } else {
                        Vec::new()
                    }
                }
                Pattern::Record {
                    fields: patterns, ..
                } if patterns.len() == fields.len()
                    && patterns.iter().all(|(name, pattern)| {
                        fields.contains_key(name) && self.is_irrefutable(pattern)
                    }) =>
                {
                    vec![name.into()]
                }
                _ => Vec::new(),
            };
        }
        // Host enum paths already have portable identities in the host table.
        match pattern {
            Pattern::Path { path, .. }
                if self.declarations.enum_variants(ty).is_empty()
                    && matches!(ty, Type::Named { name, .. } if self.enums.contains_key(name)) =>
            {
                path.last().cloned().into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn check_pattern(&mut self, pattern: &Pattern, ty: &Type) {
        if matches!(
            ty,
            Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
        ) {
            return;
        }
        let Some(variant) = self.pattern_variant(pattern).cloned() else {
            return;
        };
        let Some(fields) = self.declarations.resolved_variant_fields(&variant, ty) else {
            self.diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "variant `{}` does not belong to matched type `{ty}`",
                    variant.canonical_path
                ),
                pattern.span(),
            ));
            return;
        };
        let tuple = matches!(variant.inferred_type, Some(Type::Function { .. }));
        let valid = match pattern {
            Pattern::Binding { .. } | Pattern::Path { .. } => !tuple && fields.is_empty(),
            Pattern::TupleVariant {
                fields: patterns, ..
            } => tuple && patterns.len() == fields.len(),
            Pattern::Record {
                fields: patterns, ..
            } => {
                !tuple
                    && patterns.len() == fields.len()
                    && patterns.iter().all(|(name, _)| fields.contains_key(name))
            }
            _ => true,
        };
        if !valid {
            self.diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "pattern shape does not match variant `{}`",
                    variant.canonical_path
                ),
                pattern.span(),
            ));
            return;
        }
        match pattern {
            Pattern::TupleVariant {
                fields: patterns, ..
            } => {
                for (index, pattern) in patterns.iter().enumerate() {
                    if let Some(ty) = fields.get(&index.to_string()) {
                        self.check_pattern(pattern, ty);
                    }
                }
            }
            Pattern::Record {
                fields: patterns, ..
            } => {
                for (name, pattern) in patterns {
                    if let Some(ty) = fields.get(name) {
                        self.check_pattern(pattern, ty);
                    }
                }
            }
            _ => {}
        }
    }
}
