//! Feed consecutive verified loads directly to the integer operation that consumes them.
use super::{super::Instruction, BytecodeFunction, Op, word};
use std::collections::HashMap;

pub(super) fn bind_inputs(
    function: &BytecodeFunction,
    operations: &mut [Op],
    base: usize,
) -> Box<[u8]> {
    let mut literals = Vec::new();
    let mut cached = HashMap::new();
    let mut literal = |constant: usize| {
        *cached.entry(constant).or_insert_with(|| {
            let (kind, bits) = word::literal(&function.constants[constant]).unwrap();
            let offset = (base + literals.len()) as u32;
            literals.extend_from_slice(&bits.to_le_bytes()[..kind.width().bytes()]);
            offset
        })
    };
    for pc in 1..operations.len() {
        let Op::Binary {
            dst,
            lhs,
            rhs,
            op,
            run,
            prefix: 0,
        } = operations[pc]
        else {
            continue;
        };
        let (mut left, mut right) = (lhs, rhs);
        let mut nearer = None;
        // Keep an entry for each original PC. A jump into the second load or the
        // binary sees exactly the operands that its own predecessors supplied.
        for prefix in 1..=2.min(pc) {
            let at = pc - prefix;
            let Some((target, source)) = input(
                operations[at],
                &function.instructions[at].instruction,
                lhs,
                rhs,
                &mut literal,
            ) else {
                break;
            };
            // Fold only independent definitions of the two consumed registers.
            if nearer.is_some_and(|(t, s)| target == t || target == s || source == t) {
                break;
            }
            if target == lhs {
                left = source;
            } else {
                right = source;
            }
            operations[at] = Op::Binary {
                dst,
                lhs: left,
                rhs: right,
                op,
                run,
                prefix: prefix as u8,
            };
            nearer = Some((target, source));
        }
    }
    literals.into_boxed_slice()
}

fn input(
    op: Op,
    instruction: &Instruction,
    lhs: u32,
    rhs: u32,
    literal: &mut impl FnMut(usize) -> u32,
) -> Option<(u32, u32)> {
    // A local assignment must stay visible even if the next operation reads it.
    match (op, instruction) {
        (
            Op::Copy8(target, source)
            | Op::Copy16(target, source)
            | Op::Copy32(target, source)
            | Op::Copy64(target, source)
            | Op::Copy128(target, source),
            Instruction::TakeLocal { .. }
            | Instruction::Move { .. }
            | Instruction::ApplyStorage { .. },
        ) if target == lhs || target == rhs => Some((target, source)),
        (
            Op::Immediate8(target, _)
            | Op::Immediate16(target, _)
            | Op::Immediate32(target, _)
            | Op::Immediate64(target, _)
            | Op::Immediate128(target, _)
            | Op::WideLiteral { dst: target, .. },
            Instruction::LoadConstant { constant, .. },
        ) if target == lhs || target == rhs => Some((target, literal(*constant))),
        _ => None,
    }
}
