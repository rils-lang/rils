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
        MatchPattern::Tuple(elements) | MatchPattern::Array(elements) => {
            for (index, child) in elements.iter().enumerate() {
                if child.has_binding() {
                    collect(child, &bind_field(value, None, index)?, bindings)?;
                }
            }
        }
        MatchPattern::Record {
            variant, fields, ..
        } => {
            for (index, child) in fields {
                if child.has_binding() {
                    collect(child, &bind_field(value, *variant, *index)?, bindings)?;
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
                        collect(child, &bind_field(value, Some(id.index), index)?, bindings)?;
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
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
