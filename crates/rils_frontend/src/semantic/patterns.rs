use super::{DeclarationTypeResolver, NominalOwner};
use crate::{
    analysis::AnalysisDiagnostic,
    ast::{Literal, Pattern},
};

/// Declaration-order index and its prepared native projection, if the owner has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantId<O> {
    pub owner: O,
    pub index: usize,
    pub native: Option<rils_builtins::SumBranch>,
}

/// A checked arm. Named fields retain source evaluation order and carry their
/// declaration-order slots, which are shared by all generic instantiations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatchPattern<O, B, L> {
    Wildcard,
    Binding(B),
    At {
        binding: B,
        pattern: Box<Self>,
    },
    Or(Vec<Self>),
    Literal(L),
    Tuple {
        prefix: Vec<Self>,
        suffix: Vec<Self>,
        has_rest: bool,
    },
    Array {
        prefix: Vec<Self>,
        suffix: Vec<Self>,
        has_rest: bool,
    },
    Variant {
        id: VariantId<O>,
        /// Absent for a unit variant, present even for a zero-field tuple variant.
        fields: Option<Vec<Self>>,
    },
    Record {
        owner: O,
        variant: Option<usize>,
        fields: Vec<(usize, Self)>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedBinding {
    pub name: String,
    pub mutable: bool,
}

pub type ResolvedPattern = MatchPattern<NominalOwner, ResolvedBinding, Literal>;

impl<O, B, L> MatchPattern<O, B, L> {
    pub fn has_binding(&self) -> bool {
        match self {
            Self::Binding(_) | Self::At { .. } => true,
            Self::Or(alternatives) => alternatives.iter().any(Self::has_binding),
            Self::Tuple { prefix, suffix, .. } | Self::Array { prefix, suffix, .. } => {
                prefix.iter().chain(suffix).any(Self::has_binding)
            }
            Self::Record { fields, .. } => fields.iter().any(|(_, pat)| pat.has_binding()),
            Self::Variant {
                fields: Some(fields),
                ..
            } => fields.iter().any(Self::has_binding),
            _ => false,
        }
    }
}

pub fn split_rest(elements: &[Pattern]) -> (&[Pattern], &[Pattern], bool) {
    if let Some(pos) = elements
        .iter()
        .position(|element| matches!(element, Pattern::Rest { .. }))
    {
        (&elements[..pos], &elements[pos + 1..], true)
    } else {
        (elements, &[], false)
    }
}

pub(super) fn resolve(
    declarations: &DeclarationTypeResolver,
    module: &[String],
    self_type: Option<&str>,
    host: Option<&rils_host::HostContract>,
    pattern: &Pattern,
) -> Result<ResolvedPattern, AnalysisDiagnostic> {
    let canonical = |path: &[String]| match (self_type, path.split_first()) {
        (Some(owner), Some((first, suffix))) if first == "Self" => std::iter::once(owner)
            .chain(suffix.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join("::"),
        _ => path.join("::"),
    };
    let child = |pattern: &Pattern| resolve(declarations, module, self_type, host, pattern);
    let positional = |name: &str, fields: Option<&[Pattern]>| {
        use super::declaration_types::VariantShape;
        let (id, shape) = declarations
            .positional_variant(name, module, host)
            .ok_or_else(|| {
                AnalysisDiagnostic::error(format!("unknown enum variant `{name}`"), pattern.span())
            })?;
        match (shape, fields) {
            (VariantShape::Unit, None) => Ok(MatchPattern::Variant { id, fields: None }),
            (VariantShape::Tuple(arity), Some(fields)) => {
                let (prefix, suffix, has_rest) = split_rest(fields);
                let ok = if has_rest {
                    prefix.len() + suffix.len() <= arity
                } else {
                    fields.len() == arity
                };
                if !ok {
                    return Err(AnalysisDiagnostic::error(
                        format!("pattern shape does not match variant `{name}`"),
                        pattern.span(),
                    ));
                }
                let mut resolved = Vec::with_capacity(arity);
                for field in prefix {
                    resolved.push(child(field)?);
                }
                if has_rest {
                    let omitted = arity - prefix.len() - suffix.len();
                    resolved.extend(std::iter::repeat_n(MatchPattern::Wildcard, omitted));
                }
                for field in suffix {
                    resolved.push(child(field)?);
                }
                Ok(MatchPattern::Variant {
                    id,
                    fields: Some(resolved),
                })
            }
            _ => Err(AnalysisDiagnostic::error(
                format!("pattern shape does not match variant `{name}`"),
                pattern.span(),
            )),
        }
    };
    Ok(match pattern {
        Pattern::Wildcard { .. } | Pattern::Rest { .. } => MatchPattern::Wildcard,
        Pattern::Binding {
            name,
            mutable: false,
            ..
        } if declarations.variant(name, module).is_some() => positional(name, None)?,
        Pattern::Binding { name, mutable, .. } => MatchPattern::Binding(ResolvedBinding {
            name: name.clone(),
            mutable: *mutable,
        }),
        Pattern::At {
            name,
            mutable,
            pattern,
            ..
        } => MatchPattern::At {
            binding: ResolvedBinding {
                name: name.clone(),
                mutable: *mutable,
            },
            pattern: Box::new(child(pattern)?),
        },
        Pattern::Or { patterns, .. } => {
            MatchPattern::Or(patterns.iter().map(child).collect::<Result<_, _>>()?)
        }
        Pattern::Literal { value, .. } => MatchPattern::Literal(value.clone()),
        Pattern::Tuple { elements, .. } => {
            let (prefix, suffix, has_rest) = split_rest(elements);
            MatchPattern::Tuple {
                prefix: prefix.iter().map(child).collect::<Result<_, _>>()?,
                suffix: suffix.iter().map(child).collect::<Result<_, _>>()?,
                has_rest,
            }
        }
        Pattern::Array { elements, .. } => {
            let (prefix, suffix, has_rest) = split_rest(elements);
            MatchPattern::Array {
                prefix: prefix.iter().map(child).collect::<Result<_, _>>()?,
                suffix: suffix.iter().map(child).collect::<Result<_, _>>()?,
                has_rest,
            }
        }
        Pattern::Path { path, .. } => positional(&canonical(path), None)?,
        Pattern::TupleVariant { path, fields, .. } => positional(&canonical(path), Some(fields))?,
        Pattern::Record {
            path,
            fields,
            field_spans,
            has_rest,
            span,
        } => {
            let name = canonical(path);
            let layout = declarations.pattern_fields(&name, module).ok_or_else(|| {
                AnalysisDiagnostic::error(
                    format!("expected a struct or record variant for pattern `{name}`"),
                    *span,
                )
            })?;
            let mut seen = vec![false; layout.len()];
            let mut resolved = Vec::with_capacity(fields.len());
            for (position, (name, field)) in fields.iter().enumerate() {
                let span = field_spans
                    .get(position)
                    .copied()
                    .unwrap_or_else(|| field.span());
                let index = layout.field_index(name).ok_or_else(|| {
                    AnalysisDiagnostic::error(format!("unknown pattern field `{name}`"), span)
                })?;
                if std::mem::replace(&mut seen[index], true) {
                    return Err(AnalysisDiagnostic::error(
                        format!("duplicate pattern field `{name}`"),
                        span,
                    ));
                }
                resolved.push((index, child(field)?));
            }
            if !*has_rest && resolved.len() != layout.len() {
                return Err(AnalysisDiagnostic::error(
                    format!("pattern for `{name}` must cover all fields"),
                    *span,
                ));
            }
            MatchPattern::Record {
                owner: layout.owner,
                variant: layout.variant,
                fields: resolved,
            }
        }
    })
}
