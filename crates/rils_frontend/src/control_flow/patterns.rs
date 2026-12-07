//! Resolve each constructor and its concrete fields before testing coverage.
use super::coverage::{Constructor, Cover, Form};
use super::*;
use crate::analysis::ExternalModuleExport;

fn referent(mut ty: &Type) -> &Type {
    while let Type::Reference { inner, .. } = ty {
        ty = inner;
    }
    ty
}

const MAX_EXHAUSTIVE_ARRAY_LEN: usize = 256;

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

    pub(super) fn coverage_pattern(&mut self, pattern: &Pattern, ty: &Type) -> Option<Cover> {
        let ty = referent(ty);
        let path = match pattern {
            Pattern::Wildcard { .. } => return Some(Cover::Any),
            Pattern::Literal { value, .. } => {
                let name = match value {
                    Literal::Unit if matches!(ty, Type::Unit) => "()".into(),
                    Literal::Bool(b) if matches!(ty, Type::Bool) => b.to_string(),
                    _ => literal_key(value)?,
                };
                return Some(Cover::Case(Constructor::unit(name), vec![]));
            }
            Pattern::Tuple { elements, .. } => {
                let Type::Tuple(types) = ty else {
                    return None;
                };
                if elements.len() != types.len() {
                    return None;
                }
                let ctor = tuple_constructor(types);
                let fields = elements
                    .iter()
                    .zip(types)
                    .map(|(child, ty)| self.coverage_pattern(child, ty))
                    .collect::<Option<_>>()?;
                return Some(Cover::Case(ctor, fields));
            }
            Pattern::Array { elements, .. } => {
                let Type::Array { element, length } = ty else {
                    return None;
                };
                if elements.len() != *length {
                    return None;
                }
                let ctor = array_constructor(element, *length);
                let fields = elements
                    .iter()
                    .map(|child| self.coverage_pattern(child, element))
                    .collect::<Option<_>>()?;
                return Some(Cover::Case(ctor, fields));
            }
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
                Pattern::Binding { .. } => return Some(Cover::Any),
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
        let fields = children
            .into_iter()
            .zip(&ctor.fields)
            .map(|(child, (_, ty))| self.coverage_pattern(child, ty))
            .collect::<Option<_>>()?;
        Some(Cover::Case(ctor, fields))
    }
}

impl Constructor {
    fn pattern_fields<'p>(&self, pattern: &'p Pattern) -> Option<Vec<&'p Pattern>> {
        match pattern {
            Pattern::Binding { .. } | Pattern::Path { .. } if self.form == Form::Unit => {
                Some(Vec::new())
            }
            Pattern::TupleVariant { fields, .. }
                if self.form == Form::Tuple && fields.len() == self.fields.len() =>
            {
                Some(fields.iter().collect())
            }
            Pattern::Record { fields, .. }
                if self.form != Form::Tuple && fields.len() == self.fields.len() =>
            {
                let named: HashMap<_, _> = fields.iter().map(|(name, p)| (name, p)).collect();
                self.fields
                    .iter()
                    .map(|(name, _)| named.get(name).copied())
                    .collect()
            }
            _ => None,
        }
    }
}
