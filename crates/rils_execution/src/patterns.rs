//! Probe an entire pattern before committing any owned field moves.
use std::rc::Rc;

use rils_frontend::{ast::EnumVariant, semantic::MatchPattern};
use rils_value::DynamicPathStep;

use crate::value::{
    StructType, Value,
    borrowed_sum::{self, Branch},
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
        MatchPattern::Path(path) | MatchPattern::TupleVariant { path, .. } => {
            let fields = match pattern {
                MatchPattern::TupleVariant { fields, .. } => Some(fields.as_slice()),
                _ => None,
            };
            if let Some(branch) = sum_pattern(path, fields) {
                if sum::branch(value)? != Some(branch) {
                    return Ok(false);
                }
                return match fields {
                    Some([child]) if requires_probe(child) => {
                        matches(context, child, &sum::borrow_payload(value, branch)?)
                    }
                    _ => Ok(true),
                };
            }
            let Some(active) = enum_variant(value)? else {
                return Ok(false);
            };
            if !active
                .definition
                .name
                .split("::")
                .chain([active.name()])
                .eq(path.iter().map(String::as_str))
            {
                return Ok(false);
            }
            match (active.declaration(), fields) {
                (EnumVariant::Unit { .. }, None) => Ok(true),
                (
                    EnumVariant::Tuple {
                        fields: declared, ..
                    },
                    Some(fields),
                ) if declared.len() == fields.len() => {
                    for (index, child) in fields.iter().enumerate() {
                        if !field_matches(context, child, value, Some(active.index), index)? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
                _ => Ok(false),
            }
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
        MatchPattern::TupleVariant { path, fields }
            if fields.iter().any(MatchPattern::has_binding) =>
        {
            if let Some(branch) = sum_pattern(path, Some(fields)) {
                let payload = if value.as_reference().is_some() {
                    borrowed_sum::bind_payload(value, branch)?
                } else {
                    sum::bind_payload(value, branch)?
                };
                collect(&fields[0], &payload, bindings)?;
            } else {
                let active = enum_variant(value)?.ok_or("expected enum payload")?;
                for (index, child) in fields.iter().enumerate() {
                    if child.has_binding() {
                        collect(
                            child,
                            &field(value, Some(active.index), index, Access::Bind)?,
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

fn sum_pattern<T>(path: &[String], fields: Option<&[T]>) -> Option<Branch> {
    let (name, owner) = path.split_last()?;
    let branch = match owner {
        [owner] => sum::declared_branch(owner, name),
        _ => sum::declared_branch(&owner.join("::"), name),
    }?;
    matches!(
        (branch, fields),
        (Branch::None, None) | (Branch::Some | Branch::Ok | Branch::Err, Some([_]))
    )
    .then_some(branch)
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
