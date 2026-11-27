//! Slots reachable through references or arbitrary values retain ordinary VM storage.
use super::super::{BytecodeFunction, BytecodePlace, BytecodeProjection, HirPattern, Instruction};
use super::word::{Kind, literal};
use std::rc::Rc;

pub(in crate::image) const NO_SLOT: u32 = u32::MAX;

pub(in crate::image) fn managed_map(slots: &[bool]) -> Rc<[u32]> {
    let mut next = 0;
    slots
        .iter()
        .map(|&managed| {
            if managed {
                let index = next;
                next += 1;
                index
            } else {
                NO_SLOT
            }
        })
        .collect()
}

pub(super) fn managed_slots(function: &BytecodeFunction, count: usize) -> Vec<bool> {
    let local = |index: usize| function.register_count + index;
    let mut managed = vec![false; count];
    let mut edges = vec![Vec::new(); count];
    managed[local(0)..local(function.capture_count)].fill(true);
    for (i, annotation) in function.parameter_types.iter().enumerate() {
        managed[local(function.capture_count + i)] =
            annotation.as_ref().and_then(Kind::from_type).is_none();
    }
    for item in &function.instructions {
        use Instruction::*;
        match &item.instruction {
            LoadConstant {
                destination,
                constant,
            } => {
                managed[*destination] |= literal(&function.constants[*constant]).is_none();
            }
            TakeLocal {
                destination,
                local: src,
            } => edges[local(*src)].push(*destination),
            Move {
                destination,
                source,
            } => edges[*source].push(*destination),
            ApplyStorage {
                destination,
                source,
                expected,
            } if Kind::from_type(expected).is_some() => {
                edges[*source].push(*destination);
            }
            StoreLocal { local: dst, source }
            | InitLocal {
                local: dst, source, ..
            } => {
                let dst = local(*dst);
                edges[*source].push(dst);
                edges[dst].push(*source);
                if let InitLocal {
                    module_slot,
                    type_annotation,
                    ..
                } = &item.instruction
                {
                    managed[dst] |= module_slot.is_some()
                        || type_annotation
                            .as_ref()
                            .is_some_and(|ty| Kind::from_type(ty).is_none());
                }
            }
            DropLocal { .. }
            | IntegerBinary { .. }
            | Jump { .. }
            | Branch { .. }
            | Return { .. }
            | MatchFail => {}
            BindModuleLocal { local: index, .. } => managed[local(*index)] = true,
            BorrowLocal {
                destination,
                local: src,
                ..
            } => {
                managed[*destination] = true;
                managed[local(*src)] = true;
            }
            BorrowPlace {
                destination, place, ..
            }
            | TakePlace { destination, place } => {
                managed[*destination] = true;
                pin_place(&mut managed, function.register_count, place);
            }
            StorePlace { source, place } => {
                managed[*source] = true;
                pin_place(&mut managed, function.register_count, place);
            }
            LoadFunction { destination, .. } | BuildOptionNone { destination, .. } => {
                managed[*destination] = true
            }
            CreateClosure {
                destination,
                captures,
                ..
            } => {
                managed[*destination] = true;
                for &index in captures {
                    managed[local(index)] = true;
                }
            }
            ApplyStorage {
                destination,
                source,
                ..
            }
            | BindMethod {
                destination,
                receiver: source,
                ..
            }
            | BorrowTemporary {
                destination,
                source,
                ..
            }
            | Reborrow {
                destination,
                source,
                ..
            }
            | Dereference {
                destination,
                source,
            }
            | FollowReference {
                destination,
                source,
            }
            | StoreDereference {
                reference: destination,
                source,
            }
            | IntoIterator {
                destination,
                source,
            }
            | Unary {
                destination,
                operand: source,
                ..
            }
            | Cast {
                destination,
                source,
                ..
            }
            | BuildOptionSome {
                destination,
                source,
                ..
            }
            | BuildResultOk {
                destination,
                source,
                ..
            }
            | BuildResultErr {
                destination,
                source,
                ..
            }
            | TryResult {
                destination,
                source,
            }
            | IteratorNext {
                destination,
                iterator: source,
                ..
            } => {
                managed[*destination] = true;
                managed[*source] = true;
            }
            Binary {
                destination,
                left,
                right,
                ..
            }
            | BuildRepeatArray {
                destination,
                value: left,
                count: right,
                ..
            }
            | BuildRange {
                destination,
                start: left,
                end: right,
            } => {
                for &slot in [destination, left, right] {
                    managed[slot] = true;
                }
            }
            Call {
                destination,
                arguments,
                ..
            }
            | CallValue {
                destination,
                arguments,
                ..
            }
            | CallImport {
                destination,
                arguments,
                ..
            }
            | CallNative {
                destination,
                arguments,
                ..
            }
            | Construct {
                destination,
                fields: arguments,
                ..
            }
            | BuildTuple {
                destination,
                elements: arguments,
                ..
            }
            | BuildArray {
                destination,
                elements: arguments,
                ..
            } => {
                managed[*destination] = true;
                for &slot in arguments {
                    managed[slot] = true;
                }
                if let CallValue { callee, .. } = &item.instruction {
                    managed[*callee] = true;
                }
            }
            BindPattern { source, pattern }
            | MatchPattern {
                source, pattern, ..
            } => {
                managed[*source] = true;
                if let MatchPattern {
                    destination, bind, ..
                } = &item.instruction
                {
                    managed[*destination] = true;
                    if !bind {
                        continue;
                    }
                }
                pin_bindings(&mut managed[function.register_count..], pattern);
            }
        }
    }

    // A managed producer can yield an arbitrary/native host descriptor. A compact
    // producer can still publish one copy to a managed consumer at the boundary.
    let mut pending: Vec<_> = (0..count).filter(|&i| managed[i]).collect();
    while let Some(slot) = pending.pop() {
        for &next in &edges[slot] {
            if !std::mem::replace(&mut managed[next], true) {
                pending.push(next);
            }
        }
    }
    managed
}

fn pin_place(managed: &mut [bool], registers: usize, place: &BytecodePlace) {
    managed[registers + place.local] = true;
    for projection in &place.projections {
        if let BytecodeProjection::Index(index) = projection {
            managed[*index] = true;
        }
    }
}

fn pin_bindings(locals: &mut [bool], pattern: &HirPattern) {
    match pattern {
        HirPattern::Binding(index) => locals[*index] = true,
        HirPattern::Variant { fields, .. } => {
            for child in fields.iter().flatten() {
                pin_bindings(locals, child);
            }
        }
        HirPattern::Record { fields, .. } => {
            for (_, child) in fields {
                pin_bindings(locals, child);
            }
        }
        HirPattern::Literal(_) | HirPattern::Wildcard => {}
    }
}
