//! Probe an entire pattern before committing any owned field moves.
use std::rc::Rc;

use rils_frontend::semantic::MatchPattern;
use rils_value::DynamicPathStep;

mod probe;
pub use probe::matches;

use crate::value::{
    StructType, Value, borrowed_sum,
    native_instance::{NativeEnumVariant, NativeInstancePlace},
    sum,
};

pub enum Nominal<'a> {
    Struct(&'a Rc<StructType>),
    Enum(&'a NativeEnumVariant),
}

pub trait PatternContext {
    type Owner;
    type Literal;
    fn owner_matches(&self, expected: &Self::Owner, actual: Nominal<'_>) -> Result<bool, String>;
    fn literal_value(&self, literal: &Self::Literal) -> Result<Value, String>;
}

type Pattern<C, B> = MatchPattern<<C as PatternContext>::Owner, B, <C as PatternContext>::Literal>;

/// Expands `Or` patterns that carry variable bindings into sequential alternatives
/// while keeping binding-free `Or` nodes intact for direct probing.
pub fn expand_binding_ors<O: Clone, B: Clone, L: Clone>(
    pattern: &MatchPattern<O, B, L>,
) -> Vec<MatchPattern<O, B, L>> {
    if !pattern.has_binding() {
        return vec![pattern.clone()];
    }
    match pattern {
        MatchPattern::Wildcard | MatchPattern::Binding(_) | MatchPattern::Literal(_) => {
            vec![pattern.clone()]
        }
        MatchPattern::Or(alternatives) => {
            alternatives.iter().flat_map(expand_binding_ors).collect()
        }
        MatchPattern::At { binding, pattern } => expand_binding_ors(pattern)
            .into_iter()
            .map(|inner| MatchPattern::At {
                binding: binding.clone(),
                pattern: Box::new(inner),
            })
            .collect(),
        MatchPattern::Tuple {
            prefix,
            suffix,
            has_rest,
        } => {
            let prefix_sets = expand_list(prefix);
            let suffix_sets = expand_list(suffix);
            let mut out = Vec::with_capacity(prefix_sets.len() * suffix_sets.len());
            for p in &prefix_sets {
                for s in &suffix_sets {
                    out.push(MatchPattern::Tuple {
                        prefix: p.clone(),
                        suffix: s.clone(),
                        has_rest: *has_rest,
                    });
                }
            }
            out
        }
        MatchPattern::Array {
            prefix,
            suffix,
            has_rest,
        } => {
            let prefix_sets = expand_list(prefix);
            let suffix_sets = expand_list(suffix);
            let mut out = Vec::with_capacity(prefix_sets.len() * suffix_sets.len());
            for p in &prefix_sets {
                for s in &suffix_sets {
                    out.push(MatchPattern::Array {
                        prefix: p.clone(),
                        suffix: s.clone(),
                        has_rest: *has_rest,
                    });
                }
            }
            out
        }
        MatchPattern::Variant {
            id,
            fields: Some(fields),
        } => expand_list(fields)
            .into_iter()
            .map(|expanded| MatchPattern::Variant {
                id: id.clone(),
                fields: Some(expanded),
            })
            .collect(),
        MatchPattern::Variant { id, fields: None } => {
            vec![MatchPattern::Variant {
                id: id.clone(),
                fields: None,
            }]
        }
        MatchPattern::Record {
            owner,
            variant,
            fields,
        } => {
            let children: Vec<_> = fields.iter().map(|(_, pat)| pat.clone()).collect();
            expand_list(&children)
                .into_iter()
                .map(|expanded| MatchPattern::Record {
                    owner: owner.clone(),
                    variant: *variant,
                    fields: fields
                        .iter()
                        .map(|(index, _)| *index)
                        .zip(expanded)
                        .collect(),
                })
                .collect()
        }
    }
}

fn expand_list<O: Clone, B: Clone, L: Clone>(
    items: &[MatchPattern<O, B, L>],
) -> Vec<Vec<MatchPattern<O, B, L>>> {
    let mut rows = vec![Vec::with_capacity(items.len())];
    for item in items {
        let alts = expand_binding_ors(item);
        if alts.len() == 1 {
            let only = alts.into_iter().next().unwrap();
            for row in &mut rows {
                row.push(only.clone());
            }
        } else {
            let mut next = Vec::with_capacity(rows.len() * alts.len());
            for row in &rows {
                for alt in &alts {
                    let mut copy = row.clone();
                    copy.push(alt.clone());
                    next.push(copy);
                }
            }
            rows = next;
        }
    }
    rows
}

pub fn match_and_bind<C: PatternContext, B: Clone>(
    context: &C,
    pattern: &Pattern<C, B>,
    value: &Value,
    bindings: &mut Vec<(B, Value)>,
) -> Result<bool, String> {
    if !matches(context, pattern, value)? {
        return Ok(false);
    }
    collect(context, pattern, value, bindings)?;
    Ok(true)
}

pub fn collect_bindings<C: PatternContext, B: Clone>(
    context: &C,
    pattern: &Pattern<C, B>,
    value: &Value,
    bindings: &mut Vec<(B, Value)>,
) -> Result<(), String> {
    collect(context, pattern, value, bindings)
}

fn collect<C: PatternContext, B: Clone>(
    context: &C,
    pattern: &Pattern<C, B>,
    value: &Value,
    bindings: &mut Vec<(B, Value)>,
) -> Result<(), String> {
    match pattern {
        MatchPattern::Binding(binding) => {
            bindings.push((binding.clone(), clone_or_reborrow(value)?));
        }
        MatchPattern::At { binding, pattern } => {
            // Bind subpatterns first (Copy fields or shared projections) so `value` stays
            // intact before binding `binding` (which may move an owned non-Copy value).
            if pattern.has_binding() {
                collect(context, pattern, value, bindings)?;
            }
            bindings.push((binding.clone(), clone_or_reborrow(value)?));
        }
        MatchPattern::Or(alternatives) => {
            for alt in alternatives {
                if matches(context, alt, value)? {
                    collect(context, alt, value, bindings)?;
                    break;
                }
            }
        }
        MatchPattern::Tuple {
            prefix,
            suffix,
            has_rest,
        }
        | MatchPattern::Array {
            prefix,
            suffix,
            has_rest,
        } => {
            for (index, child) in prefix.iter().enumerate() {
                if child.has_binding() {
                    collect(context, child, &bind_field(value, None, index)?, bindings)?;
                }
            }
            if *has_rest && suffix.iter().any(MatchPattern::has_binding) {
                let len = sequence_len(value)?;
                let suffix_start = len
                    .checked_sub(suffix.len())
                    .ok_or_else(|| "sequence pattern suffix exceeds length".to_owned())?;
                for (offset, child) in suffix.iter().enumerate() {
                    if child.has_binding() {
                        collect(
                            context,
                            child,
                            &bind_field(value, None, suffix_start + offset)?,
                            bindings,
                        )?;
                    }
                }
            }
        }
        MatchPattern::Record {
            variant, fields, ..
        } => {
            for (index, child) in fields {
                if child.has_binding() {
                    collect(
                        context,
                        child,
                        &bind_field(value, *variant, *index)?,
                        bindings,
                    )?;
                }
            }
        }
        MatchPattern::Variant {
            id,
            fields: Some(fields),
        } if fields.iter().any(MatchPattern::has_binding) => {
            if let Some(branch) = id.native {
                let payload = if value.as_reference().is_some() {
                    borrowed_sum::bind_payload(value, branch)?
                } else {
                    sum::bind_payload(value, branch)?
                };
                collect(context, &fields[0], &payload, bindings)?;
            } else {
                for (index, child) in fields.iter().enumerate() {
                    if child.has_binding() {
                        collect(
                            context,
                            child,
                            &bind_field(value, Some(id.index), index)?,
                            bindings,
                        )?;
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn clone_or_reborrow(value: &Value) -> Result<Value, String> {
    if let Some(reference) = value.as_reference() {
        Ok(Value::from_reference(Rc::new(
            reference.reborrow(reference.mutable)?,
        )))
    } else {
        Ok(value.clone())
    }
}

fn sequence_len(value: &Value) -> Result<usize, String> {
    crate::value::borrowed::with_raw_read(value, |read| {
        read.with_referent(|read, _| {
            let crate::value::borrowed::Read::View(view) = read else {
                return Err("expected tuple or array value".into());
            };
            let layout = view.layout()?;
            match layout.rils_type() {
                crate::Type::Tuple(types) => Ok(types.len()),
                crate::Type::Array { length, .. } => Ok(*length),
                _ => Err("expected tuple or array value".into()),
            }
        })?
    })?
}

fn bind_field(value: &Value, variant: Option<usize>, index: usize) -> Result<Value, String> {
    let step = DynamicPathStep::Field(index);
    if let Some(reference) = value.as_reference() {
        let parent = match variant {
            Some(v) => Rc::new(
                reference
                    .project_native_variant(v)?
                    .ok_or("expected native variant payload")?,
            ),
            None => reference,
        };
        let child = parent
            .project_native_step(step)?
            .ok_or("expected native field")?;
        return Ok(Value::from_reference(Rc::new(
            child.reborrow(child.mutable)?,
        )));
    }
    let Value::Dynamic(object) = value else {
        return Err("expected native aggregate".into());
    };
    let mut place = NativeInstancePlace::new(object.clone())?;
    if let Some(v) = variant {
        place = place.project(DynamicPathStep::Variant(v))?;
    }
    place.project(step)?.take()
}
