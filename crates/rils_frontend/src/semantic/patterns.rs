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
    Literal(L),
    Tuple(Vec<Self>),
    Array(Vec<Self>),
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

pub type ResolvedPattern = MatchPattern<NominalOwner, String, Literal>;

impl<O, B, L> MatchPattern<O, B, L> {
    pub fn has_binding(&self) -> bool {
        match self {
            Self::Binding(_) => true,
            Self::Tuple(elements) | Self::Array(elements) => elements.iter().any(Self::has_binding),
            Self::Record { fields, .. } => fields.iter().any(|(_, pat)| pat.has_binding()),
            Self::Variant {
                fields: Some(fields),
                ..
            } => fields.iter().any(Self::has_binding),
            _ => false,
        }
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
        if shape != fields.map_or(VariantShape::Unit, |f| VariantShape::Tuple(f.len())) {
            return Err(AnalysisDiagnostic::error(
                format!("pattern shape does not match variant `{name}`"),
                pattern.span(),
            ));
        }
        Ok(MatchPattern::Variant {
            id,
            fields: fields
                .map(|f| f.iter().map(child).collect::<Result<_, _>>())
                .transpose()?,
        })
    };
    Ok(match pattern {
        Pattern::Wildcard { .. } => MatchPattern::Wildcard,
        Pattern::Binding { name, .. } if declarations.variant(name, module).is_some() => {
            positional(name, None)?
        }
        Pattern::Binding { name, .. } => MatchPattern::Binding(name.clone()),
        Pattern::Literal { value, .. } => MatchPattern::Literal(value.clone()),
        Pattern::Tuple { elements, .. } => {
            MatchPattern::Tuple(elements.iter().map(child).collect::<Result<_, _>>()?)
        }
        Pattern::Array { elements, .. } => {
            MatchPattern::Array(elements.iter().map(child).collect::<Result<_, _>>()?)
        }
        Pattern::Path { path, .. } => positional(&canonical(path), None)?,
        Pattern::TupleVariant { path, fields, .. } => positional(&canonical(path), Some(fields))?,
        Pattern::Record {
            path,
            fields,
            field_spans,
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
            if resolved.len() != layout.len() {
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
