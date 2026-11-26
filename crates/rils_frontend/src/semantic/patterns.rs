use super::{DeclarationTypeResolver, RecordOwner};
use crate::{
    Type,
    analysis::AnalysisDiagnostic,
    ast::{Literal, Pattern},
};

/// A checked arm. Named fields retain source evaluation order and carry their
/// declaration-order slots, which are shared by all generic instantiations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatchPattern<O, B, L> {
    Wildcard,
    Binding(B),
    Literal(L),
    TupleVariant {
        path: Vec<String>,
        fields: Vec<Self>,
    },
    Record {
        owner: O,
        variant: Option<usize>,
        fields: Vec<(usize, Self)>,
    },
    Path(Vec<String>),
}

pub type ResolvedPattern = MatchPattern<RecordOwner, String, Literal>;

impl<O, B, L> MatchPattern<O, B, L> {
    pub fn has_binding(&self) -> bool {
        match self {
            Self::Binding(_) => true,
            Self::Record { fields, .. } => fields.iter().any(|(_, pat)| pat.has_binding()),
            Self::TupleVariant { fields, .. } => fields.iter().any(Self::has_binding),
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
    let variant = |path: &[String]| {
        let name = canonical(path);
        declarations
            .variant_path(&name, module)
            .or_else(|| {
                let (owner, _, _) = declarations.builtin_pattern_variant(&name, module)?;
                Some(
                    owner
                        .split("::")
                        .chain([path.last()?.as_str()])
                        .map(str::to_owned)
                        .collect(),
                )
            })
            .or_else(|| {
                // Host enums expose their variants through the host type contract.
                let (owner, member) = name.rsplit_once("::")?;
                let Type::Named { name, .. } = declarations.resolve(&Type::named(owner), module)
                else {
                    return None;
                };
                host?
                    .host_type(&name)?
                    .enum_definition
                    .as_ref()?
                    .variants
                    .contains_key(member)
                    .then(|| {
                        name.split("::")
                            .chain([member])
                            .map(str::to_owned)
                            .collect()
                    })
            })
            .ok_or_else(|| {
                AnalysisDiagnostic::error(format!("unknown enum variant `{name}`"), pattern.span())
            })
    };
    let child = |pattern| resolve(declarations, module, self_type, host, pattern);
    Ok(match pattern {
        Pattern::Wildcard { .. } => MatchPattern::Wildcard,
        Pattern::Binding { name, .. } => match declarations.variant_path(name, module) {
            Some(path) => MatchPattern::Path(path),
            None => MatchPattern::Binding(name.clone()),
        },
        Pattern::Literal { value, .. } => MatchPattern::Literal(value.clone()),
        Pattern::Path { path, .. } => MatchPattern::Path(variant(path)?),
        Pattern::TupleVariant { path, fields, .. } => MatchPattern::TupleVariant {
            path: variant(path)?,
            fields: fields.iter().map(child).collect::<Result<_, _>>()?,
        },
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
