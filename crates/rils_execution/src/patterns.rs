//! Probe an entire pattern before committing any owned field moves.
use std::rc::Rc;

use rils_frontend::semantic::MatchPattern;
use rils_value::DynamicPathStep;

use crate::value::{
    StructType, Value, borrowed_sum,
    equality::literal_matches,
    native_instance::{NativeEnumVariant, NativeInstancePlace, enum_variant, record_definition},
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

pub fn matches<C: PatternContext, B>(
    context: &C,
    pattern: &Pattern<C, B>,
    value: &Value,
) -> Result<bool, String> {
    match pattern {
        MatchPattern::Wildcard | MatchPattern::Binding(_) => Ok(true),
        MatchPattern::Literal(literal) => literal_matches(&context.literal_value(literal)?, value),
        MatchPattern::Record {
            owner,
            variant,
            fields,
        } => {
            let same = match variant {
                None => {
                    let Some(decl) = record_definition(value)? else {
                        return Ok(false);
                    };
                    context.owner_matches(owner, Nominal::Struct(&decl))?
                }
                Some(expected) => {
                    let Some(active) = enum_variant(value)? else {
                        return Ok(false);
                    };
                    context.owner_matches(owner, Nominal::Enum(&active))?
                        && active.index == *expected
                }
            };
            if !same {
                return Ok(false);
            }
            for (index, child) in fields {
                if !field_matches(context, child, value, *variant, *index)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        MatchPattern::Variant { id, fields } => {
            if let Some(branch) = id.native {
                if sum::branch(value)? != Some(branch) {
                    return Ok(false);
                }
                return match fields.as_deref() {
                    Some([child]) if requires_probe(child) => {
                        matches(context, child, &sum::probe_payload(value, branch)?)
                    }
                    _ => Ok(true),
                };
            }
            let Some(active) = enum_variant(value)? else {
                return Ok(false);
            };
            if !context.owner_matches(&id.owner, Nominal::Enum(&active))?
                || active.index != id.index
            {
                return Ok(false);
            }
            if let Some(fields) = fields {
                for (index, child) in fields.iter().enumerate() {
                    if !field_matches(context, child, value, Some(id.index), index)? {
                        return Ok(false);
                    }
                }
            }
            Ok(true)
        }
    }
}

fn requires_probe<O, B, L>(pattern: &MatchPattern<O, B, L>) -> bool {
    !matches!(pattern, MatchPattern::Wildcard | MatchPattern::Binding(_))
}

fn field_matches<C: PatternContext, B>(
    context: &C,
    child: &Pattern<C, B>,
    value: &Value,
    variant: Option<usize>,
    index: usize,
) -> Result<bool, String> {
    if !requires_probe(child) {
        return Ok(true);
    }
    matches(
        context,
        child,
        &field(value, variant, index, Access::Probe)?,
    )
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
    collect(pattern, value, bindings)?;
    Ok(true)
}

fn collect<O, B: Clone, L>(
    pattern: &MatchPattern<O, B, L>,
    value: &Value,
    bindings: &mut Vec<(B, Value)>,
) -> Result<(), String> {
    match pattern {
        MatchPattern::Binding(binding) => bindings.push((binding.clone(), value.clone())),
        MatchPattern::Record {
            variant, fields, ..
        } => {
            for (index, child) in fields {
                if child.has_binding() {
                    collect(
                        child,
                        &field(value, *variant, *index, Access::Bind)?,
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
                collect(&fields[0], &payload, bindings)?;
            } else {
                for (index, child) in fields.iter().enumerate() {
                    if child.has_binding() {
                        collect(
                            child,
                            &field(value, Some(id.index), index, Access::Bind)?,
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

#[derive(Clone, Copy)]
enum Access {
    Probe,
    Bind,
}

fn field(
    value: &Value,
    variant: Option<usize>,
    index: usize,
    access: Access,
) -> Result<Value, String> {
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
        let reference = match access {
            Access::Probe => child,
            Access::Bind => child.reborrow(child.mutable)?,
        };
        return Ok(Value::from_reference(Rc::new(reference)));
    }
    let Value::Dynamic(object) = value else {
        return Err("expected native aggregate".into());
    };
    let mut place = NativeInstancePlace::new(object.clone())?;
    if let Some(v) = variant {
        place = place.project(DynamicPathStep::Variant(v))?;
    }
    let child = place.project(step)?;
    match access {
        Access::Probe => Ok(Value::from_reference(Rc::new(child.borrow(false, None)?))),
        Access::Bind => child.take(),
    }
}
