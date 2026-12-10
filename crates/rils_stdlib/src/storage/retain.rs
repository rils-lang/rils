//! In-place predicate retention for `HashMap`, `BTreeMap`, `HashSet`, `BTreeSet`, and `BinaryHeap`.

use std::cmp::Ordering;

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use super::{EntrySchema, SequenceMutation};

fn publish_unit<C: NativeCallContext>(context: &C) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<()>(Type::Unit),
        (),
    )?)
}

fn read_bool<C: NativeCallContext>(context: &C, value: &C::Value) -> Result<bool, C::Error> {
    context.read(value, |read| match read {
        NativeRead::View(view) => view.with_rust::<bool, _>(|b| *b),
        NativeRead::Leaf(leaf) => leaf.with_rust::<bool, _>(|b| *b),
        NativeRead::Str(_) | NativeRead::Host(_) => Err("retain predicate must return bool".into()),
    })
}

fn prepare_retain<C: NativeCallContext>(
    context: &C,
    owner: &C::Value,
    schema: &EntrySchema,
) -> Result<(usize, rils_value::SequenceIteratorLease), C::Error> {
    context.read(owner, |read| {
        let NativeRead::View(view) = read else {
            return Err("collection retain requires native sequence storage".into());
        };
        let layout = view.layout()?;
        schema.validate(&layout)?;
        let borrows = view.sequence_borrows()?;
        borrows.check_structural_mutation()?;
        let lease = borrows.begin_mut_iteration()?;
        Ok((view.sequence_len()?, lease))
    })
}

fn compact_keep_mask<C: NativeCallContext>(
    context: &C,
    owner: &C::Value,
    keep: &[bool],
) -> Result<usize, C::Error> {
    context.with_storage_mut(owner, |mut storage| {
        let mut write = 0usize;
        for (read, &kept) in keep.iter().enumerate() {
            if kept {
                if write != read {
                    storage.swap_sequence_items(write, read)?;
                }
                write += 1;
            }
        }
        if write < keep.len() {
            storage.truncate_sequence(write)?;
        }
        Ok(write)
    })
}

/// Retains only entries of a `HashMap` or `BTreeMap` for which `predicate(&K, &mut V)` returns `true`.
/// Preserves relative order (keeping `BTreeMap` sorted without `Ord`) and invalidates `HashMap` `KeyIndex` lazily.
pub fn map_retain<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let [owner, predicate]: [C::Value; 2] = arguments
        .try_into()
        .map_err(|_| String::from("map retain expects receiver and predicate"))?;
    let (len, lease) = prepare_retain(context, &owner, schema)?;
    let key_steps = schema.parameter_path(0)?;
    let val_steps = schema.parameter_path(1)?;
    let mut keep = Vec::with_capacity(len);
    for index in 0..len {
        let entry = context.project_mut(&owner, DynamicPathStep::Index(index))?;
        let key_ref = entry.clone_or_project_key(context, &key_steps)?;
        let val_ref = entry.clone_or_project_val_mut(context, &val_steps)?;
        drop(entry);
        let decision = context.call_callable(&predicate, vec![key_ref, val_ref])?;
        keep.push(read_bool(context, &decision)?);
    }
    drop(lease);
    compact_keep_mask(context, &owner, &keep)?;
    publish_unit(context)
}

trait EntryProject<C: NativeCallContext> {
    fn clone_or_project_key(
        &self,
        context: &C,
        steps: &[DynamicPathStep],
    ) -> Result<C::Value, C::Error>;
    fn clone_or_project_val_mut(
        &self,
        context: &C,
        steps: &[DynamicPathStep],
    ) -> Result<C::Value, C::Error>;
}

impl<C: NativeCallContext> EntryProject<C> for C::Value {
    fn clone_or_project_key(
        &self,
        context: &C,
        steps: &[DynamicPathStep],
    ) -> Result<C::Value, C::Error> {
        let mut current = context.shared_reference(self)?;
        for &step in steps {
            current = context.project(&current, step)?;
        }
        Ok(current)
    }

    fn clone_or_project_val_mut(
        &self,
        context: &C,
        steps: &[DynamicPathStep],
    ) -> Result<C::Value, C::Error> {
        let mut current = context.mutable_reference(self)?;
        for &step in steps {
            current = context.project_mut(&current, step)?;
        }
        Ok(current)
    }
}

/// Retains only elements of a `HashSet` or `BTreeSet` for which `predicate(&T)` returns `true`.
/// Preserves relative order (keeping `BTreeSet` sorted without `Ord`) and invalidates `HashSet` `KeyIndex` lazily.
pub fn set_retain<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let [owner, predicate]: [C::Value; 2] = arguments
        .try_into()
        .map_err(|_| String::from("set retain expects receiver and predicate"))?;
    let (len, lease) = prepare_retain(context, &owner, schema)?;
    let mut keep = Vec::with_capacity(len);
    for index in 0..len {
        let item_ref = context.project(&owner, DynamicPathStep::Index(index))?;
        let decision = context.call_callable(&predicate, vec![item_ref])?;
        keep.push(read_bool(context, &decision)?);
    }
    drop(lease);
    compact_keep_mask(context, &owner, &keep)?;
    publish_unit(context)
}

/// Retains only elements of a `BinaryHeap` for which `predicate(&T)` returns `true`,
/// then restores max-heap order via bottom-up Floyd's heapify when any element was removed.
pub fn heap_retain<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let [owner, predicate]: [C::Value; 2] = arguments
        .try_into()
        .map_err(|_| String::from("heap retain expects receiver and predicate"))?;
    let (len, lease) = prepare_retain(context, &owner, schema)?;
    let mut keep = Vec::with_capacity(len);
    for index in 0..len {
        let item_ref = context.project(&owner, DynamicPathStep::Index(index))?;
        let decision = context.call_callable(&predicate, vec![item_ref])?;
        keep.push(read_bool(context, &decision)?);
    }
    drop(lease);
    let kept = compact_keep_mask(context, &owner, &keep)?;
    if kept < len && kept > 1 {
        heapify_sequence(context, &owner, kept)?;
    }
    publish_unit(context)
}

fn compare_heap_indices<C: NativeCallContext>(
    context: &mut C,
    owner: &C::Value,
    left_index: usize,
    right_index: usize,
) -> Result<Ordering, C::Error> {
    let left = context.project(owner, DynamicPathStep::Index(left_index))?;
    let right = context.project(owner, DynamicPathStep::Index(right_index))?;
    crate::stdlib::comparison::context::compare(context, &left, &right)
}

fn heapify_sequence<C: NativeCallContext>(
    context: &mut C,
    owner: &C::Value,
    len: usize,
) -> Result<(), C::Error> {
    for start in (0..len / 2).rev() {
        let mut parent = start;
        loop {
            let left = parent * 2 + 1;
            if left >= len {
                break;
            }
            let right = left + 1;
            let best = if right < len
                && compare_heap_indices(context, owner, right, left)? == Ordering::Greater
            {
                right
            } else {
                left
            };
            if compare_heap_indices(context, owner, best, parent)? != Ordering::Greater {
                break;
            }
            context.with_storage_mut(owner, |mut storage| {
                storage.swap_sequence_items(parent, best)
            })?;
            parent = best;
        }
    }
    Ok(())
}
