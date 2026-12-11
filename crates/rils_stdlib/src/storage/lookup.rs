//! Shared borrowed-reference lookup publication and map slot queries for collections.

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::Type;
use rils_value::{DynamicPathStep, DynamicValue};

use super::{EntrySchema, EntryShape, hashed, ordered};

const HASH_MAP_SCHEMA: EntrySchema = EntrySchema {
    target: None,
    owner: "HashMap",
    parameters: 2,
    entry: EntryShape::Tuple(&[EntryShape::Parameter(0), EntryShape::Parameter(1)]),
};

const BTREE_MAP_SCHEMA: EntrySchema = EntrySchema {
    target: None,
    owner: "BTreeMap",
    parameters: 2,
    entry: EntryShape::Tuple(&[EntryShape::Parameter(0), EntryShape::Parameter(1)]),
};

fn project_parameter<C: NativeCallContext>(
    context: &C,
    owner: &C::Value,
    schema: &EntrySchema,
    slot: usize,
    parameter: usize,
    mutable: bool,
) -> Result<C::Value, C::Error> {
    let mut value = if mutable {
        context.project_mut(owner, DynamicPathStep::Index(slot))?
    } else {
        context.project(owner, DynamicPathStep::Index(slot))?
    };
    for step in schema.parameter_path(parameter)? {
        value = if mutable {
            context.project_mut(&value, step)?
        } else {
            context.project(&value, step)?
        };
    }
    Ok(value)
}

pub(super) fn publish_option_ref<C: NativeCallContext>(
    context: &mut C,
    owner: &C::Value,
    schema: &EntrySchema,
    parameter: usize,
    mutable: bool,
    slot: Option<usize>,
) -> Result<C::Value, C::Error> {
    if mutable {
        let _ = context.mutable_reference(owner)?;
    }
    let item_ty = context.read(owner, |read| match read {
        NativeRead::View(view) => Ok(schema
            .parameter_layout(view.layout()?.as_ref(), parameter)?
            .rils_type()
            .clone()),
        _ => Err("collection requires native sequence storage".into()),
    })?;
    let ref_ty = Type::Reference {
        mutable,
        inner: Box::new(item_ty),
    };
    let option_ty = Type::Option(Box::new(ref_ty.clone()));
    let option_layout = context.layout(&option_ty)?;
    let encoded = match slot {
        Some(slot) => {
            let projected = project_parameter(context, owner, schema, slot, parameter, mutable)?;
            let ref_layout = context.layout(&ref_ty)?;
            let item = context.encode_owned(projected, ref_layout)?;
            DynamicValue::some(option_layout, item)?
        }
        None => DynamicValue::none(option_layout)?,
    };
    context.publish(encoded)
}

pub(super) fn publish_option_key_value_ref<C: NativeCallContext>(
    context: &mut C,
    owner: &C::Value,
    schema: &EntrySchema,
    slot: Option<usize>,
) -> Result<C::Value, C::Error> {
    let (key_ty, val_ty) = context.read(owner, |read| match read {
        NativeRead::View(view) => {
            let layout = view.layout()?;
            Ok((
                schema
                    .parameter_layout(layout.as_ref(), 0)?
                    .rils_type()
                    .clone(),
                schema
                    .parameter_layout(layout.as_ref(), 1)?
                    .rils_type()
                    .clone(),
            ))
        }
        _ => Err("collection requires native sequence storage".into()),
    })?;
    let key_ref_ty = Type::Reference {
        mutable: false,
        inner: Box::new(key_ty),
    };
    let val_ref_ty = Type::Reference {
        mutable: false,
        inner: Box::new(val_ty),
    };
    let pair_ty = Type::Tuple(vec![key_ref_ty.clone(), val_ref_ty.clone()]);
    let option_ty = Type::Option(Box::new(pair_ty.clone()));
    let option_layout = context.layout(&option_ty)?;
    let encoded = match slot {
        Some(slot) => {
            let key_proj = project_parameter(context, owner, schema, slot, 0, false)?;
            let val_proj = project_parameter(context, owner, schema, slot, 1, false)?;
            let key_layout = context.layout(&key_ref_ty)?;
            let val_layout = context.layout(&val_ref_ty)?;
            let pair_layout = context.layout(&pair_ty)?;
            let key_val = context.encode_owned(key_proj, key_layout)?;
            let val_val = context.encode_owned(val_proj, val_layout)?;
            let pair = DynamicValue::record(pair_layout, vec![key_val, val_val])?;
            DynamicValue::some(option_layout, pair)?
        }
        None => DynamicValue::none(option_layout)?,
    };
    context.publish(encoded)
}

/// Resolves the storage slot of `key` in a `HashMap` using declared `Hash` and `PartialEq` callbacks.
pub fn hash_map_lookup_slot<C: NativeCallContext>(
    context: &mut C,
    owner: &C::Value,
    key: &C::Value,
) -> Result<Option<usize>, C::Error> {
    hashed::lookup_slot(context, owner, &HASH_MAP_SCHEMA, key)
}

/// Resolves the storage slot of `key` in a `BTreeMap` using declared `Ord` comparisons.
pub fn btree_map_lookup_slot<C: NativeCallContext>(
    context: &mut C,
    owner: &C::Value,
    key: &C::Value,
) -> Result<Option<usize>, C::Error> {
    ordered::lookup_slot(context, owner, &BTREE_MAP_SCHEMA, key)
}
