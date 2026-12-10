//! Set relations and algebra use the same hash and equality callbacks as lookup.
use super::*;
use crate::storage::{OwnedSequence, SetAlgebra, SetRelations};

impl<C: NativeCallContext> HashAccess<'_, C> {
    fn compatible(&self, other: &Self) -> Result<(usize, usize, Rc<DynamicLayout>), C::Error> {
        let (left, layout) = self.sequence()?;
        let (right, other_layout) = other.sequence()?;
        if !layout.compatible_with(&other_layout) {
            return Err("set operands have different native layouts"
                .to_owned()
                .into());
        }
        Ok((left, right, layout))
    }

    fn all_in(&self, other: &Self, disjoint: bool) -> Result<bool, C::Error> {
        let _left_lease = self.lease()?;
        let _right_lease = other.lease()?;
        let (length, _, _) = self.compatible(other)?;
        for index in 0..length {
            let item = self.parameter(index, 0)?;
            if other.position(&item)?.slot.is_some() == disjoint {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn merge(&self, other: &Self, mode: Algebra) -> Result<OwnedSequence, C::Error> {
        let _left_lease = self.lease()?;
        let _right_lease = other.lease()?;
        let (left_len, right_len, layout) = self.compatible(other)?;
        let item_layout = self.schema.parameter_layout(&layout, 0)?;
        let mut selected = Vec::new();
        for index in 0..left_len {
            let item = self.parameter(index, 0)?;
            let present = other.position(&item)?.slot.is_some();
            if matches!(mode, Algebra::Union)
                || (matches!(mode, Algebra::Intersection) && present)
                || (matches!(mode, Algebra::Difference | Algebra::Symmetric) && !present)
            {
                selected.push((false, index));
            }
        }
        if matches!(mode, Algebra::Union | Algebra::Symmetric) {
            for index in 0..right_len {
                let item = other.parameter(index, 0)?;
                if self.position(&item)?.slot.is_none() {
                    selected.push((true, index));
                }
            }
        }
        let mut values = Vec::with_capacity(selected.len());
        for (right, index) in selected {
            values.push((if right { other } else { self }).clone_parameter(
                index,
                0,
                item_layout.clone(),
            )?);
        }
        Ok(OwnedSequence::from_elements(values))
    }
}

#[derive(Clone, Copy)]
enum Algebra {
    Union,
    Intersection,
    Difference,
    Symmetric,
}

impl<C: NativeCallContext> SetRelations for HashAccess<'_, C> {
    type RelationOutput = Result<bool, C::Error>;
    fn is_subset(&self, other: &Self, policy: KeyPolicy) -> Self::RelationOutput {
        hash_policy(policy)?;
        self.all_in(other, false)
    }
    fn is_superset(&self, other: &Self, policy: KeyPolicy) -> Self::RelationOutput {
        hash_policy(policy)?;
        other.all_in(self, false)
    }
    fn is_disjoint(&self, other: &Self, policy: KeyPolicy) -> Self::RelationOutput {
        hash_policy(policy)?;
        self.all_in(other, true)
    }
}

impl<C: NativeCallContext> SetAlgebra for HashAccess<'_, C> {
    type Storage = OwnedSequence;
    type AlgebraOutput<R> = Result<R, C::Error>;
    fn union<R>(
        &self,
        other: &Self,
        policy: KeyPolicy,
        wrap: impl FnOnce(Self::Storage) -> R,
    ) -> Self::AlgebraOutput<R> {
        hash_policy(policy)?;
        self.merge(other, Algebra::Union).map(wrap)
    }
    fn intersection<R>(
        &self,
        other: &Self,
        policy: KeyPolicy,
        wrap: impl FnOnce(Self::Storage) -> R,
    ) -> Self::AlgebraOutput<R> {
        hash_policy(policy)?;
        self.merge(other, Algebra::Intersection).map(wrap)
    }
    fn difference<R>(
        &self,
        other: &Self,
        policy: KeyPolicy,
        wrap: impl FnOnce(Self::Storage) -> R,
    ) -> Self::AlgebraOutput<R> {
        hash_policy(policy)?;
        self.merge(other, Algebra::Difference).map(wrap)
    }
    fn symmetric_difference<R>(
        &self,
        other: &Self,
        policy: KeyPolicy,
        wrap: impl FnOnce(Self::Storage) -> R,
    ) -> Self::AlgebraOutput<R> {
        hash_policy(policy)?;
        self.merge(other, Algebra::Symmetric).map(wrap)
    }
}

fn args<V>(arguments: Vec<V>) -> Result<(V, V), String> {
    let mut arguments = arguments.into_iter();
    Ok((
        arguments.next().ok_or("missing receiver")?,
        arguments.next().ok_or("missing set")?,
    ))
}

macro_rules! relation_handler {
    ($name:ident, $method:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let (left, right) = args(arguments)?;
            let shared = Rc::new(RefCell::new(&mut *context));
            let a = HashAccess {
                context: shared.clone(),
                owner: &left,
                schema,
            };
            let b = HashAccess {
                context: shared.clone(),
                owner: &right,
                schema,
            };
            let result = crate::stdlib::collections::HashSet::<C::Value, _>::with_storage(a)
                .$method(&crate::stdlib::collections::HashSet::with_storage(b))?;
            drop(shared);
            publish_bool(context, result)
        }
    };
}
relation_handler!(set_subset, is_subset);
relation_handler!(set_superset, is_superset);
relation_handler!(set_disjoint, is_disjoint);

macro_rules! algebra_handler {
    ($name:ident, $method:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let (left, right) = args(arguments)?;
            let shared = Rc::new(RefCell::new(&mut *context));
            let a = HashAccess {
                context: shared.clone(),
                owner: &left,
                schema,
            };
            let b = HashAccess {
                context: shared.clone(),
                owner: &right,
                schema,
            };
            let result = crate::stdlib::collections::HashSet::<C::Value, _>::with_storage(a)
                .$method(&crate::stdlib::collections::HashSet::with_storage(b))?
                .into_storage();
            drop(shared);
            let layout = context.read(&left, |read| match read {
                NativeRead::View(view) => view.layout(),
                _ => Err("hash collection requires native sequence storage".into()),
            })?;
            context.publish(DynamicValue::sequence_from_elements(
                layout,
                result.into_elements(),
            )?)
        }
    };
}
algebra_handler!(set_union, union);
algebra_handler!(set_intersection, intersection);
algebra_handler!(set_difference, difference);
algebra_handler!(set_symmetric_difference, symmetric_difference);

const HASH_SET_SCHEMA: EntrySchema = EntrySchema {
    target: None,
    owner: "HashSet",
    parameters: 1,
    entry: crate::storage::EntryShape::Parameter(0),
};

impl<C: NativeCallContext> HashAccess<'_, C> {
    fn set_equal(&self, other: &Self) -> Result<bool, C::Error> {
        let _left_lease = self.lease()?;
        let _right_lease = other.lease()?;
        let (left_len, right_len, _) = self.compatible(other)?;
        if left_len != right_len {
            return Ok(false);
        }
        for index in 0..left_len {
            let item = self.parameter(index, 0)?;
            if other.position(&item)?.slot.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

pub fn set_equal_values<C: NativeCallContext>(
    context: &mut C,
    left: &C::Value,
    right: &C::Value,
) -> Result<bool, C::Error> {
    let shared = Rc::new(RefCell::new(&mut *context));
    let a = HashAccess {
        context: shared.clone(),
        owner: left,
        schema: &HASH_SET_SCHEMA,
    };
    let b = HashAccess {
        context: shared.clone(),
        owner: right,
        schema: &HASH_SET_SCHEMA,
    };
    a.set_equal(&b)
}

pub fn set_eq<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let (left, right) = args(arguments)?;
    let shared = Rc::new(RefCell::new(&mut *context));
    let a = HashAccess {
        context: shared.clone(),
        owner: &left,
        schema,
    };
    let b = HashAccess {
        context: shared.clone(),
        owner: &right,
        schema,
    };
    let result = a.set_equal(&b)?;
    drop(shared);
    publish_bool(context, result)
}
