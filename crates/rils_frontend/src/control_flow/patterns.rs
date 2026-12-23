//! Resolve each constructor and its concrete fields before testing coverage.
use super::coverage::{Constructor, Cover, Form};
use super::*;
use crate::{analysis::ExternalModuleExport, semantic::split_rest};

fn referent(mut ty: &Type) -> &Type {
    while let Type::Reference { inner, .. } = ty {
        ty = inner;
    }
    ty
}

const MAX_EXHAUSTIVE_ARRAY_LEN: usize = 256;
const MAX_OR_EXPANSION: usize = 256;

fn tuple_constructor(elements: &[Type]) -> Constructor {
    Constructor {
        name: format!("tuple#{}", elements.len()),
        form: Form::TupleLiteral,
        fields: elements
            .iter()
            .enumerate()
            .map(|(index, ty)| (index.to_string(), ty.clone()))
            .collect(),
    }
}

fn array_constructor(element: &Type, length: usize) -> Constructor {
    Constructor {
        name: format!("array#{length}"),
        form: Form::Array,
        fields: (0..length)
            .map(|index| (index.to_string(), element.clone()))
            .collect(),
    }
}

fn combine_child_covers(groups: Vec<Vec<Cover>>) -> Option<Vec<Vec<Cover>>> {
    let mut rows = vec![Vec::with_capacity(groups.len())];
    for group in groups {
        if group.is_empty() {
            return Some(Vec::new());
        }
        let next_len = rows.len().saturating_mul(group.len());
        if next_len > MAX_OR_EXPANSION {
            return None;
        }
        let mut expanded = Vec::with_capacity(next_len);
        for row in &rows {
            for item in &group {
                let mut next = row.clone();
                next.push(item.clone());
                expanded.push(next);
            }
        }
        rows = expanded;
    }
    Some(rows)
}

impl Checker<'_> {
    fn variant_constructor(
        &self,
        variant: &ExternalModuleExport,
        ty: &Type,
    ) -> Option<Constructor> {
        let fields = self.declarations.resolved_variant_fields(variant, ty)?;
        let name = variant.canonical_path.rsplit("::").next()?.to_owned();
        let tuple = matches!(variant.inferred_type, Some(Type::Function { .. }));
        let form = if tuple {
            Form::Tuple
        } else if fields.is_empty() {
            Form::Unit
        } else {
            Form::Record
        };
        Some(Constructor { name, form, fields })
    }

    pub(super) fn constructors(&self, ty: &Type) -> Option<Vec<Constructor>> {
        let ty = referent(ty);
        if matches!(ty, Type::Unit) {
            return Some(vec![Constructor::unit("()".into())]);
        }
        if matches!(ty, Type::Bool) {
            return Some(
                ["true", "false"]
                    .map(|name| Constructor::unit(name.into()))
                    .into(),
            );
        }
        if let Type::Tuple(elements) = ty {
            return Some(vec![tuple_constructor(elements)]);
        }
        if let Type::Array { element, length } = ty {
            return (*length <= MAX_EXHAUSTIVE_ARRAY_LEN)
                .then(|| vec![array_constructor(element, *length)]);
        }
        if let Type::Named { name, .. } = ty
            && let Some(fields) = self.declarations.record_fields(ty)
        {
            return Some(vec![Constructor {
                name: name.clone(),
                form: Form::Record,
                fields,
            }]);
        }
        let variants = self.declarations.enum_variants(ty);
        if !variants.is_empty() {
            return variants
                .into_iter()
                .map(|variant| self.variant_constructor(variant, ty))
                .collect();
        }
        let Type::Named { name, .. } = ty else {
            return None;
        };
        self.enums
            .get(name)
            .map(|names| names.iter().cloned().map(Constructor::unit).collect())
    }

    pub(super) fn coverage_patterns(&mut self, pattern: &Pattern, ty: &Type) -> Option<Vec<Cover>> {
        let ty = referent(ty);
        let path = match pattern {
            Pattern::Wildcard { .. } | Pattern::Rest { .. } => return Some(vec![Cover::Any]),
            Pattern::At { pattern, .. } => return self.coverage_patterns(pattern, ty),
            Pattern::Or { patterns, .. } => {
                let mut combined = Vec::new();
                for alt in patterns {
                    let covers = self.coverage_patterns(alt, ty)?;
                    combined.extend(covers);
                    if combined.len() > MAX_OR_EXPANSION {
                        return None;
                    }
                }
                return Some(combined);
            }
            Pattern::Literal { value, .. } => {
                let name = match value {
                    Literal::Unit if matches!(ty, Type::Unit) => "()".into(),
                    Literal::Bool(b) if matches!(ty, Type::Bool) => b.to_string(),
                    _ => literal_key(value)?,
                };
                return Some(vec![Cover::Case(Constructor::unit(name), vec![])]);
            }
            Pattern::Tuple { elements, .. } => {
                let Type::Tuple(types) = ty else {
                    return None;
                };
                let (prefix, suffix, has_rest) = split_rest(elements);
                let ok = if has_rest {
                    prefix.len() + suffix.len() <= types.len()
                } else {
                    elements.len() == types.len()
                };
                if !ok {
                    return None;
                }
                let ctor = tuple_constructor(types);
                let mut groups = Vec::with_capacity(types.len());
                for (child, child_ty) in prefix.iter().zip(types) {
                    groups.push(self.coverage_patterns(child, child_ty)?);
                }
                if has_rest {
                    let omitted = types.len() - prefix.len() - suffix.len();
                    groups.extend(std::iter::repeat_n(vec![Cover::Any], omitted));
                    let suffix_start = types.len() - suffix.len();
                    for (child, child_ty) in suffix.iter().zip(&types[suffix_start..]) {
                        groups.push(self.coverage_patterns(child, child_ty)?);
                    }
                }
                let expanded = combine_child_covers(groups)?;
                return Some(
                    expanded
                        .into_iter()
                        .map(|fields| Cover::Case(ctor.clone(), fields))
                        .collect(),
                );
            }
            Pattern::Array { elements, .. } => {
                let Type::Array { element, length } = ty else {
                    return None;
                };
                if *length > MAX_EXHAUSTIVE_ARRAY_LEN {
                    return None;
                }
                let (prefix, suffix, has_rest) = split_rest(elements);
                let ok = if has_rest {
                    prefix.len() + suffix.len() <= *length
                } else {
                    elements.len() == *length
                };
                if !ok {
                    return None;
                }
                let ctor = array_constructor(element, *length);
                let mut groups = Vec::with_capacity(*length);
                for child in prefix {
                    groups.push(self.coverage_patterns(child, element)?);
                }
                if has_rest {
                    let omitted = *length - prefix.len() - suffix.len();
                    groups.extend(std::iter::repeat_n(vec![Cover::Any], omitted));
                    for child in suffix {
                        groups.push(self.coverage_patterns(child, element)?);
                    }
                }
                let expanded = combine_child_covers(groups)?;
                return Some(
                    expanded
                        .into_iter()
                        .map(|fields| Cover::Case(ctor.clone(), fields))
                        .collect(),
                );
            }
            Pattern::Binding { mutable: true, .. } => return Some(vec![Cover::Any]),
            Pattern::Binding { name, .. } => name.clone(),
            Pattern::Path { path, .. }
            | Pattern::TupleVariant { path, .. }
            | Pattern::Record { path, .. } => path.join("::"),
        };
        let variant = self.declarations.variant(&path, &self.module);
        let ctor = if let Some(variant) = variant {
            let Some(ctor) = self.variant_constructor(variant, ty) else {
                if !matches!(
                    ty,
                    Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
                ) {
                    self.diagnostics.push(AnalysisDiagnostic::error(
                        format!(
                            "variant `{}` does not belong to matched type `{ty}`",
                            variant.canonical_path
                        ),
                        pattern.span(),
                    ));
                }
                return None;
            };
            ctor
        } else {
            match pattern {
                Pattern::Binding { .. } => return Some(vec![Cover::Any]),
                Pattern::Record { .. } => {
                    let Type::Named { name, .. } = ty else {
                        return None;
                    };
                    let owner = self.declarations.constructor_type(&path, &[], &self.module);
                    if !matches!(owner, Type::Named { name: owner, .. } if owner == *name) {
                        return None;
                    }
                    Constructor {
                        name: name.clone(),
                        form: Form::Record,
                        fields: self.declarations.record_fields(ty)?,
                    }
                }
                // Manifest variants may have no source export. Their resolved owner
                // must still agree with the scrutinee before they count toward coverage.
                Pattern::Path { .. } => {
                    let (owner, member) = path.rsplit_once("::")?;
                    let owner = if owner == "Self" {
                        self.impl_type.clone()?
                    } else {
                        self.declarations.constructor_type(owner, &[], &self.module)
                    };
                    let Type::Named { name, .. } = owner else {
                        return None;
                    };
                    if !self
                        .enums
                        .get(&name)?
                        .iter()
                        .any(|variant| variant == member)
                    {
                        return None;
                    }
                    if !matches!(ty, Type::Named { name: expected, .. } if expected == &name) {
                        if ty.is_type_witness() {
                            self.diagnostics.push(AnalysisDiagnostic::error(
                                format!("variant `{path}` does not belong to matched type `{ty}`"),
                                pattern.span(),
                            ));
                        }
                        return None;
                    }
                    Constructor::unit(member.to_owned())
                }
                _ => return None,
            }
        };
        let Some(children) = ctor.pattern_fields(pattern) else {
            let kind = if variant.is_some() {
                "variant"
            } else {
                "struct"
            };
            self.diagnostics.push(AnalysisDiagnostic::error(
                format!("pattern shape does not match {kind} `{path}`"),
                pattern.span(),
            ));
            return None;
        };
        let mut groups = Vec::with_capacity(ctor.fields.len());
        for (child, (_, field_ty)) in children.into_iter().zip(&ctor.fields) {
            match child {
                Some(child) => groups.push(self.coverage_patterns(child, field_ty)?),
                None => groups.push(vec![Cover::Any]),
            }
        }
        let expanded = combine_child_covers(groups)?;
        Some(
            expanded
                .into_iter()
                .map(|fields| Cover::Case(ctor.clone(), fields))
                .collect(),
        )
    }
}

impl Constructor {
    fn pattern_fields<'p>(&self, pattern: &'p Pattern) -> Option<Vec<Option<&'p Pattern>>> {
        match pattern {
            Pattern::Binding { .. } | Pattern::Path { .. } if self.form == Form::Unit => {
                Some(Vec::new())
            }
            Pattern::TupleVariant { fields, .. } if self.form == Form::Tuple => {
                let (prefix, suffix, has_rest) = split_rest(fields);
                if has_rest {
                    if prefix.len() + suffix.len() > self.fields.len() {
                        return None;
                    }
                    let omitted = self.fields.len() - prefix.len() - suffix.len();
                    let mut out = Vec::with_capacity(self.fields.len());
                    out.extend(prefix.iter().map(Some));
                    out.extend(std::iter::repeat_n(None, omitted));
                    out.extend(suffix.iter().map(Some));
                    Some(out)
                } else if fields.len() == self.fields.len() {
                    Some(fields.iter().map(Some).collect())
                } else {
                    None
                }
            }
            Pattern::Record {
                fields, has_rest, ..
            } if self.form != Form::Tuple => {
                let named: HashMap<_, _> = fields.iter().map(|(name, p)| (name, p)).collect();
                if !*has_rest && fields.len() != self.fields.len() {
                    return None;
                }
                let mut out = Vec::with_capacity(self.fields.len());
                for (name, _) in &self.fields {
                    match named.get(name).copied() {
                        Some(pat) => out.push(Some(pat)),
                        None if *has_rest => out.push(None),
                        None => return None,
                    }
                }
                if named.len() > out.iter().filter(|item| item.is_some()).count() {
                    return None;
                }
                Some(out)
            }
            _ => None,
        }
    }
}
