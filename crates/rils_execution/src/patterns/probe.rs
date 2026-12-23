//! Inspect tags and fields under the supplying storage's read guard.
use rils_frontend::semantic::MatchPattern;
use rils_value::{DynamicPathStep, DynamicValueRef};

use super::{Nominal, Pattern, PatternContext};
use crate::value::{
    Declaration, Value,
    borrowed::{Read, with_raw_read},
    borrowed_sum::Branch,
    equality::literal_matches_read,
    native_instance::{NativeEnumVariant, check_borrowable},
    record_codec::NativeRecordCodec,
};

#[derive(Clone, Copy)]
struct Source<'a> {
    codec: Option<&'a NativeRecordCodec>,
    owned: bool,
}

impl Source<'_> {
    fn matches_owner<C: PatternContext>(
        self,
        context: &C,
        owner: &C::Owner,
        variant: Option<usize>,
        view: &DynamicValueRef<'_>,
    ) -> Result<bool, String> {
        let layout = view.layout()?;
        let declaration = self
            .codec
            .and_then(|codec| codec.nominal_definition(layout.rils_type()));
        match (declaration, variant) {
            (Some(Declaration::StructType(decl)), None) if !decl.opaque_native => {
                context.owner_matches(owner, Nominal::Struct(&decl))
            }
            (Some(Declaration::EnumType(decl)), Some(index)) => {
                let active = NativeEnumVariant::new(decl, view.variant_index()?)?;
                Ok(context.owner_matches(owner, Nominal::Enum(&active))? && active.index == index)
            }
            _ => Ok(false),
        }
    }

    fn probe_child<C: PatternContext, B>(
        self,
        context: &C,
        pattern: &Pattern<C, B>,
        view: DynamicValueRef<'_>,
    ) -> Result<bool, String> {
        // Taking a read projection from an owned operand requires an intact
        // child. Deeper steps are already under that same checked borrow.
        if self.owned {
            check_borrowable(&view)?;
        }
        probe(
            context,
            pattern,
            Read::View(view),
            Self {
                owned: false,
                ..self
            },
        )
    }
}

fn needs_probe<O, B, L>(pattern: &MatchPattern<O, B, L>) -> bool {
    match pattern {
        MatchPattern::Wildcard | MatchPattern::Binding(_) => false,
        MatchPattern::At { pattern, .. } => needs_probe(pattern),
        _ => true,
    }
}

pub fn matches<C: PatternContext, B>(
    context: &C,
    pattern: &Pattern<C, B>,
    value: &Value,
) -> Result<bool, String> {
    if !needs_probe(pattern) {
        return Ok(true);
    }
    let codec = match value {
        Value::Dynamic(object) => object.descriptor().metadata::<NativeRecordCodec>(),
        _ => None,
    };
    let source = Source {
        codec: codec.as_deref(),
        owned: true,
    };
    with_raw_read(value, |read| probe(context, pattern, read, source))?
}

fn probe<C: PatternContext, B>(
    context: &C,
    pattern: &Pattern<C, B>,
    read: Read<'_>,
    source: Source<'_>,
) -> Result<bool, String> {
    if let MatchPattern::Wildcard | MatchPattern::Binding(_) = pattern {
        return Ok(true);
    }
    if let MatchPattern::At { pattern, .. } = pattern {
        return probe(context, pattern, read, source);
    }
    if let MatchPattern::Or(alternatives) = pattern {
        for alt in alternatives {
            if probe(context, alt, read.clone(), source)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    read.with_referent(|read, reference| {
        if let MatchPattern::Literal(literal) = pattern {
            return literal_matches_read(&context.literal_value(literal)?, read);
        }
        let Read::View(view) = read else {
            return Ok(false);
        };
        // A reference stored inside a generic field can point into another image.
        let target_codec;
        let source = if let Some(reference) = reference {
            target_codec = reference.native_codec()?;
            Source {
                codec: target_codec.as_deref(),
                owned: false,
            }
        } else {
            source
        };
        match pattern {
            MatchPattern::Tuple {
                prefix,
                suffix,
                has_rest,
            } => {
                let layout = view.layout()?;
                let crate::Type::Tuple(types) = layout.rils_type() else {
                    return Ok(false);
                };
                let len = types.len();
                let ok = if *has_rest {
                    prefix.len() + suffix.len() <= len
                } else {
                    prefix.len() == len
                };
                if !ok {
                    return Ok(false);
                }
                for (index, child) in prefix.iter().enumerate() {
                    if !field_matches(context, child, &view, None, index, source)? {
                        return Ok(false);
                    }
                }
                if *has_rest {
                    let suffix_start = len - suffix.len();
                    for (offset, child) in suffix.iter().enumerate() {
                        if !field_matches(
                            context,
                            child,
                            &view,
                            None,
                            suffix_start + offset,
                            source,
                        )? {
                            return Ok(false);
                        }
                    }
                }
                Ok(true)
            }
            MatchPattern::Array {
                prefix,
                suffix,
                has_rest,
            } => {
                let layout = view.layout()?;
                let crate::Type::Array { length, .. } = layout.rils_type() else {
                    return Ok(false);
                };
                let len = *length;
                let ok = if *has_rest {
                    prefix.len() + suffix.len() <= len
                } else {
                    prefix.len() == len
                };
                if !ok {
                    return Ok(false);
                }
                for (index, child) in prefix.iter().enumerate() {
                    if !field_matches(context, child, &view, None, index, source)? {
                        return Ok(false);
                    }
                }
                if *has_rest {
                    let suffix_start = len - suffix.len();
                    for (offset, child) in suffix.iter().enumerate() {
                        if !field_matches(
                            context,
                            child,
                            &view,
                            None,
                            suffix_start + offset,
                            source,
                        )? {
                            return Ok(false);
                        }
                    }
                }
                Ok(true)
            }
            MatchPattern::Record {
                owner,
                variant,
                fields,
            } => {
                if !source.matches_owner(context, owner, *variant, &view)? {
                    return Ok(false);
                }
                for (index, child) in fields {
                    if !field_matches(context, child, &view, *variant, *index, source)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            MatchPattern::Variant { id, fields } => {
                if let Some(branch) = id.native {
                    if Branch::read(view.clone())? != Some(branch) {
                        return Ok(false);
                    }
                    if let Some([child]) = fields.as_deref()
                        && needs_probe(child)
                    {
                        let payload = view.project(branch.payload_step()?)?;
                        return source.probe_child(context, child, payload);
                    }
                    return Ok(true);
                }
                if !source.matches_owner(context, &id.owner, Some(id.index), &view)? {
                    return Ok(false);
                }
                if let Some(fields) = fields {
                    for (index, child) in fields.iter().enumerate() {
                        if !field_matches(context, child, &view, Some(id.index), index, source)? {
                            return Ok(false);
                        }
                    }
                }
                Ok(true)
            }
            MatchPattern::Wildcard
            | MatchPattern::Binding(_)
            | MatchPattern::At { .. }
            | MatchPattern::Or(_)
            | MatchPattern::Literal(_) => {
                unreachable!("only structural patterns require a storage view")
            }
        }
    })?
}

fn field_matches<C: PatternContext, B>(
    context: &C,
    child: &Pattern<C, B>,
    view: &DynamicValueRef<'_>,
    variant: Option<usize>,
    index: usize,
    source: Source<'_>,
) -> Result<bool, String> {
    if !needs_probe(child) {
        return Ok(true);
    }
    let field = match variant {
        Some(index_of_variant) => view
            .project(DynamicPathStep::Variant(index_of_variant))?
            .field(index)?,
        None => view.field(index)?,
    };
    source.probe_child(context, child, field)
}
