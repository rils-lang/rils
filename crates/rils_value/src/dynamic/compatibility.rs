//! Compare physical inline nodes and finite contracts at deferred boundaries.
use super::{DropKind, DynamicLayout, domain::LayoutLink};
use std::{collections::HashSet, rc::Rc};

type Pair = ((u64, usize), (u64, usize));

impl DynamicLayout {
    pub fn compatible_with(&self, other: &Self) -> bool {
        compare(self, other, &mut HashSet::new())
    }
}

fn compare(left: &DynamicLayout, right: &DynamicLayout, visited: &mut HashSet<Pair>) -> bool {
    if left.rils_type != right.rils_type
        || left.layout != right.layout
        || left.copy != right.copy
        || left.bitwise_copy != right.bitwise_copy
    {
        return false;
    }
    // Leaves have no recursive edges. Compare their exact representation before
    // allocating a visited set for composed cross-domain layouts.
    if let (
        DropKind::Rust {
            type_id: left,
            copy_handle: lc,
            ..
        },
        DropKind::Rust {
            type_id: right,
            copy_handle: rc,
            ..
        },
    ) = (&left.drop_kind, &right.drop_kind)
    {
        return left == right && lc.is_some() == rc.is_some();
    }
    let pair = (left.identity(), right.identity());
    if pair.0 == pair.1 || !visited.insert(pair) {
        return true;
    }
    match (&left.drop_kind, &right.drop_kind) {
        (
            DropKind::Option {
                item: left,
                item_offset: lo,
            },
            DropKind::Option {
                item: right,
                item_offset: ro,
            },
        ) => lo == ro && compare(left, right, visited),
        (
            DropKind::Array {
                item: left,
                length: ll,
                stride: ls,
            },
            DropKind::Array {
                item: right,
                length: rl,
                stride: rs,
            },
        ) => ll == rl && ls == rs && compare(left, right, visited),
        (DropKind::Record(left), DropKind::Record(right)) => {
            left.fields.len() == right.fields.len()
                && left.fields.iter().zip(&right.fields).all(|(left, right)| {
                    left.name() == right.name()
                        && left.offset() == right.offset()
                        && compare(left.layout(), right.layout(), visited)
                })
        }
        (DropKind::Variant(left), DropKind::Variant(right)) => {
            left.names == right.names
                && left.payload_offset == right.payload_offset
                && left.alternatives.len() == right.alternatives.len()
                && left
                    .alternatives
                    .iter()
                    .zip(&right.alternatives)
                    .all(|(left, right)| compare(left, right, visited))
        }
        (
            DropKind::Sequence {
                item: left,
                backend: lb,
            },
            DropKind::Sequence {
                item: right,
                backend: rb,
            },
        ) => lb.identity == rb.identity && compare_link(left, right, visited),
        _ => false,
    }
}

fn compare_link(left: &LayoutLink, right: &LayoutLink, visited: &mut HashSet<Pair>) -> bool {
    if left.rils_type() != right.rils_type() {
        return false;
    }
    if let (Some(left_source), Some(right_source)) = (left.source(), right.source()) {
        return Rc::ptr_eq(&left_source, &right_source)
            || (left_source.equivalent(right_source.as_ref(), left.rils_type())
                && right_source.equivalent(left_source.as_ref(), right.rils_type()));
    }
    match (left.resolve(), right.resolve()) {
        (Ok(left), Ok(right)) => compare(&left, &right, visited),
        _ => false,
    }
}
