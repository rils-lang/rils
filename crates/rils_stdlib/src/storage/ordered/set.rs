//! Set relations and algebra compare borrowed elements using the declared order.
use super::*;
use crate::storage::{OwnedSequence, SetAlgebra, SetRelations};

impl<C: NativeCallContext> OrderedAccess<'_, C> {
    fn compatible(&self, other: &Self) -> Result<(usize, usize, Rc<DynamicLayout>), C::Error> {
        let (left, layout) = self.sequence()?;
        let (right, other_layout) = other.sequence()?;
        if !layout.compatible_with(&other_layout) {
            return Err(String::from("set operands have different native layouts").into());
        }
        Ok((left, right, layout))
    }

    fn all_in(&self, other: &Self, disjoint: bool) -> Result<bool, C::Error> {
        let _left_lease = self.lease()?;
        let _right_lease = other.lease()?;
        let (length, _, _) = self.compatible(other)?;
        for index in 0..length {
            let item = self.parameter(index, 0)?;
            let present = other.position(&item)?.1;
            if present == disjoint {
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
        let (mut left, mut right) = (0, 0);
        while left < left_len && right < right_len {
            let a = self.parameter(left, 0)?;
            let b = other.parameter(right, 0)?;
            let order = crate::stdlib::comparison::context::compare(
                &mut **self.context.borrow_mut(),
                &a,
                &b,
            )?;
            match order {
                Ordering::Less => {
                    if matches!(
                        mode,
                        Algebra::Union | Algebra::Difference | Algebra::Symmetric
                    ) {
                        selected.push((false, left));
                    }
                    left += 1;
                }
                Ordering::Greater => {
                    if matches!(mode, Algebra::Union | Algebra::Symmetric) {
                        selected.push((true, right));
                    }
                    right += 1;
                }
                Ordering::Equal => {
                    if matches!(mode, Algebra::Union | Algebra::Intersection) {
                        selected.push((true, right));
                    }
                    left += 1;
                    right += 1;
                }
            }
        }
        if matches!(
            mode,
            Algebra::Union | Algebra::Difference | Algebra::Symmetric
        ) {
            selected.extend((left..left_len).map(|index| (false, index)));
        }
        if matches!(mode, Algebra::Union | Algebra::Symmetric) {
            selected.extend((right..right_len).map(|index| (true, index)));
        }
        let mut values = Vec::with_capacity(selected.len());
        for (right, index) in selected {
            let source = if right { other } else { self };
            values.push(source.clone_parameter(index, 0, item_layout.clone())?);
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

impl<C: NativeCallContext> SetRelations for OrderedAccess<'_, C> {
    type RelationOutput = Result<bool, C::Error>;
    fn is_subset(&self, other: &Self, _: KeyPolicy) -> Self::RelationOutput {
        self.all_in(other, false)
    }
    fn is_superset(&self, other: &Self, _: KeyPolicy) -> Self::RelationOutput {
        other.all_in(self, false)
    }
    fn is_disjoint(&self, other: &Self, _: KeyPolicy) -> Self::RelationOutput {
        self.all_in(other, true)
    }
}

impl<C: NativeCallContext> SetAlgebra for OrderedAccess<'_, C> {
    type Storage = OwnedSequence;
    type AlgebraOutput<R> = Result<R, C::Error>;
    fn union<R>(
        &self,
        other: &Self,
        _: KeyPolicy,
        wrap: impl FnOnce(Self::Storage) -> R,
    ) -> Self::AlgebraOutput<R> {
        self.merge(other, Algebra::Union).map(wrap)
    }
    fn intersection<R>(
        &self,
        other: &Self,
        _: KeyPolicy,
        wrap: impl FnOnce(Self::Storage) -> R,
    ) -> Self::AlgebraOutput<R> {
        self.merge(other, Algebra::Intersection).map(wrap)
    }
    fn difference<R>(
        &self,
        other: &Self,
        _: KeyPolicy,
        wrap: impl FnOnce(Self::Storage) -> R,
    ) -> Self::AlgebraOutput<R> {
        self.merge(other, Algebra::Difference).map(wrap)
    }
    fn symmetric_difference<R>(
        &self,
        other: &Self,
        _: KeyPolicy,
        wrap: impl FnOnce(Self::Storage) -> R,
    ) -> Self::AlgebraOutput<R> {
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
            let a = OrderedAccess {
                context: shared.clone(),
                owner: &left,
                schema,
            };
            let b = OrderedAccess {
                context: shared.clone(),
                owner: &right,
                schema,
            };
            let result = crate::stdlib::collections::BTreeSet::<C::Value, _>::with_storage(a)
                .$method(&crate::stdlib::collections::BTreeSet::with_storage(b))?;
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
            let a = OrderedAccess {
                context: shared.clone(),
                owner: &left,
                schema,
            };
            let b = OrderedAccess {
                context: shared.clone(),
                owner: &right,
                schema,
            };
            let result = crate::stdlib::collections::BTreeSet::<C::Value, _>::with_storage(a)
                .$method(&crate::stdlib::collections::BTreeSet::with_storage(b))?
                .into_storage();
            drop(shared);
            let layout = context.read(&left, |read| match read {
                NativeRead::View(view) => view.layout(),
                _ => Err("ordered collection requires native sequence storage".into()),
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

macro_rules! boundary_handler {
    ($name:ident, $method:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let owner = arguments
                .into_iter()
                .next()
                .ok_or_else(|| String::from("missing receiver"))?;
            let storage = OrderedAccess {
                context: Rc::new(RefCell::new(&mut *context)),
                owner: &owner,
                schema,
            };
            let result = crate::stdlib::collections::BTreeSet::<C::Value, _>::with_storage(storage)
                .$method()?;
            super::heap::publish_option(context, &owner, schema, result)
        }
    };
}
boundary_handler!(set_first_cloned, first_cloned);
boundary_handler!(set_last_cloned, last_cloned);
boundary_handler!(set_pop_first, pop_first);
boundary_handler!(set_pop_last, pop_last);
