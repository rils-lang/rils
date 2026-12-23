//! Borrowed comparison of native storage and execution handles.

use std::rc::Rc;

use rils_native::NativeRead;
use rils_value::NativeLeafRef;

use super::{ReferenceValue, Value};
use crate::Type;

use super::borrowed::{Read, with_read};

impl Value {
    /// Compare values without cloning their native payloads.
    pub fn try_equal(&self, other: &Self) -> Result<bool, String> {
        if let (Self::Native(left), Self::Native(right)) = (self, other) {
            let symbol = super::native_ops::EQUAL;
            if left.descriptor().has_method(symbol) || right.descriptor().has_method(symbol) {
                return super::native_ops::equal(left, right);
            }
        }
        with_read(self, false, |left| {
            with_read(other, false, |right| compare(left, right))
        })??
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        self.try_equal(other).unwrap_or(false)
    }
}

/// Compare the referents passed to a shared standard-library query.
pub fn borrowed_equal(left: &Value, right: &Value) -> Result<bool, String> {
    with_read(left, true, |left| {
        with_read(right, true, |right| compare(left, right))
    })??
}

/// Match a literal against the original referent, without copying a borrowed value.
/// This dereferences the scrutinee only; ordinary reference equality keeps its identity rules.
pub fn literal_matches(literal: &Value, value: &Value) -> Result<bool, String> {
    super::borrowed::with_referent(value, |read| literal_matches_read(literal, read))?
}

pub(crate) fn literal_matches_read(literal: &Value, read: Read<'_>) -> Result<bool, String> {
    let deref_literal = literal
        .as_reference()
        .is_some_and(|reference| reference.is_str_slice());
    with_read(literal, deref_literal, |literal| compare(literal, read))?
}

fn compare(left: Read<'_>, right: Read<'_>) -> Result<bool, String> {
    fn native(read: Read<'_>) -> NativeRead<'_> {
        match read {
            Read::View(view) => NativeRead::View(view),
            Read::Leaf(leaf) => NativeRead::Leaf(leaf),
            Read::Str(text) => NativeRead::Str(text),
            Read::Host(host) => NativeRead::Host(Type::named(&host.type_definition.name)),
        }
    }
    rils_stdlib::stdlib::comparison::equal_storage(native(left), native(right), equal_leaves)
}

fn equal_leaves(left: &NativeLeafRef<'_>, right: &NativeLeafRef<'_>) -> Result<bool, String> {
    if left.rils_type() != right.rils_type() {
        return Ok(false);
    }
    if left.is_rust_type::<Rc<ReferenceValue>>() && right.is_rust_type::<Rc<ReferenceValue>>() {
        return left.with_rust::<Rc<ReferenceValue>, _>(|left| {
            right.with_rust::<Rc<ReferenceValue>, _>(|right| {
                if left.is_str_slice() && right.is_str_slice() {
                    return left
                        .with_str(|a| right.with_str(|b| a == b))
                        .and_then(|inner| inner)
                        .unwrap_or(false);
                }
                if left.is_slice_view() && right.is_slice_view() {
                    return left
                        .with_borrowed_target(|a| {
                            right.with_borrowed_target(|b| match (a, b) {
                                (Read::View(a), Read::View(b)) => {
                                    let a_idx = a.indexed()?;
                                    let b_idx = b.indexed()?;
                                    let (a_start, a_end) =
                                        left.slice_window().unwrap_or((0, a_idx.len()));
                                    let (b_start, b_end) =
                                        right.slice_window().unwrap_or((0, b_idx.len()));
                                    let len = a_end - a_start;
                                    if len != b_end - b_start {
                                        return Ok(false);
                                    }
                                    let a_seq = a.layout()?.is_sequence();
                                    let b_seq = b.layout()?.is_sequence();
                                    for i in 0..len {
                                        let a_step = if a_seq {
                                            rils_value::DynamicPathStep::Index(a_start + i)
                                        } else {
                                            rils_value::DynamicPathStep::Field(a_start + i)
                                        };
                                        let b_step = if b_seq {
                                            rils_value::DynamicPathStep::Index(b_start + i)
                                        } else {
                                            rils_value::DynamicPathStep::Field(b_start + i)
                                        };
                                        if !compare(
                                            Read::View(a.project(a_step)?),
                                            Read::View(b.project(b_step)?),
                                        )? {
                                            return Ok(false);
                                        }
                                    }
                                    Ok(true)
                                }
                                _ => Ok(false),
                            })
                        })
                        .and_then(|inner| inner)
                        .and_then(|inner| inner)
                        .unwrap_or(false);
                }
                Rc::ptr_eq(left, right)
            })
        })?;
    }
    // Opaque execution handles retain their existing equality policy.
    if matches!(left.rils_type(), Type::Function { .. })
        || left.is_rust_type::<Rc<super::HostObject>>()
    {
        return Ok(false);
    }
    rils_stdlib::native::registry().equal_leaf(left, right)
}
