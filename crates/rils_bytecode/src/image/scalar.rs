//! Process-local plan for verified Copy scalars alongside owned and borrowed VM values.
use super::vm::frame::Bank;
use super::{BinaryOp, BytecodeError, BytecodeFunction, Instruction, IntegerType, Span, Value};
use std::rc::Rc;
use word::{Kind, Width};

mod boundary;
mod operands;
mod placement;
mod proof;
mod word;
pub(super) use placement::NO_SLOT;

// PCs correspond one-to-one to verified image instructions and their source spans.
#[derive(Clone, Copy)]
enum Op {
    Unreachable,
    General,
    // The transfer width is known when linking. Operands are (destination, bits/source).
    Immediate8(u32, u8),
    Immediate16(u32, u16),
    Immediate32(u32, u32),
    Immediate64(u32, u32),
    Immediate128(u32, u32),
    WideLiteral {
        dst: u32,
        constant: u32,
        width: Width,
    },
    Copy8(u32, u32),
    Copy16(u32, u32),
    Copy32(u32, u32),
    Copy64(u32, u32),
    Copy128(u32, u32),
    Publish {
        dst: u32,
        src: u32,
        kind: Kind,
    },
    Drop,
    Binary {
        dst: u32,
        lhs: u32,
        rhs: u32,
        op: BinaryOp,
        run: word::Binary,
        prefix: u8,
    },
    MixedBinary(Kind),
    Jump(u32),
    Branch {
        condition: u32,
        yes: u32,
        no: u32,
    },
    Return {
        src: u32,
        kind: Kind,
    },
}

impl Op {
    fn bind_offsets(&mut self, offsets: &[u32]) {
        let offset = |slot: &mut u32| *slot = offsets[*slot as usize];
        match self {
            Self::Immediate8(dst, _)
            | Self::Immediate16(dst, _)
            | Self::Immediate32(dst, _)
            | Self::Immediate64(dst, _)
            | Self::Immediate128(dst, _)
            | Self::WideLiteral { dst, .. } => offset(dst),
            Self::Copy8(dst, src)
            | Self::Copy16(dst, src)
            | Self::Copy32(dst, src)
            | Self::Copy64(dst, src)
            | Self::Copy128(dst, src) => {
                offset(src);
                offset(dst);
            }
            Self::Publish { src, .. } | Self::Return { src, .. } => offset(src),
            Self::Binary { dst, lhs, rhs, .. } => {
                offset(lhs);
                offset(rhs);
                offset(dst);
            }
            Self::Branch { condition, .. } => offset(condition),
            Self::General
            | Self::MixedBinary(_)
            | Self::Drop
            | Self::Jump(_)
            | Self::Unreachable => {}
        }
    }
}

pub(super) struct ScalarPlan {
    parameters: Box<[Option<(Kind, u32)>]>,
    operations: Box<[Op]>,
    bytes: usize,
    literals: Box<[u8]>,
    literal_offset: usize,
    register_offsets: Box<[u32]>,
    pub(super) managed_registers: Rc<[u32]>,
    pub(super) managed_locals: Rc<[u32]>,
}

impl ScalarPlan {
    pub(super) fn frame(&self, arguments: &[Value]) -> Option<Box<[u8]>> {
        if self.parameters.len() != arguments.len() {
            return None;
        }
        let mut slots = vec![0; self.bytes].into_boxed_slice();
        slots[self.literal_offset..][..self.literals.len()].copy_from_slice(&self.literals);
        for (parameter, value) in self.parameters.iter().zip(arguments) {
            if let Some((kind, offset)) = parameter {
                kind.store_value(value, &mut slots, *offset)?;
            }
        }
        Some(slots)
    }

    pub(super) fn execute(
        &self,
        function: &BytecodeFunction,
        slots: &mut [u8],
        registers: &mut Bank<Option<Value>>,
        instruction: &mut usize,
        steps: &mut usize,
        limit: usize,
    ) -> Result<Option<(Value, Span)>, BytecodeError> {
        let mut next = *instruction;
        'blocks: loop {
            let start = next;
            // The slice ends at the remaining instruction budget. Commit its executed
            // prefix at each transfer or error, so skipped instructions cost no steps.
            let count = (self.operations.len() - start).min(limit.saturating_sub(*steps));
            let mut operations = self.operations[start..start + count].iter().enumerate();
            while let Some((index, &op)) = operations.next() {
                let pc = start + index;
                let span = || function.instructions[pc].span;
                match op {
                    Op::General => {
                        *steps += index + 1;
                        *instruction = pc;
                        return Ok(None); // The ordinary handler executes this already charged instruction.
                    }
                    Op::Immediate8(dst, bits) => slots[dst as usize] = bits,
                    Op::Immediate16(dst, bits) => word::write(slots, dst, bits.to_le_bytes()),
                    Op::Immediate32(dst, bits) => word::write(slots, dst, bits.to_le_bytes()),
                    Op::Immediate64(dst, bits) => {
                        word::write(slots, dst, u64::from(bits).to_le_bytes())
                    }
                    Op::Immediate128(dst, bits) => {
                        word::write(slots, dst, u128::from(bits).to_le_bytes())
                    }
                    Op::WideLiteral {
                        dst,
                        constant,
                        width,
                    } => {
                        let (_, bits) =
                            word::literal(&function.constants[constant as usize]).unwrap();
                        width.write_bits(slots, dst, bits);
                    }
                    Op::Copy8(dst, src) => slots[dst as usize] = slots[src as usize],
                    Op::Copy16(dst, src) => word::copy::<2>(slots, dst, src),
                    Op::Copy32(dst, src) => word::copy::<4>(slots, dst, src),
                    Op::Copy64(dst, src) => word::copy::<8>(slots, dst, src),
                    Op::Copy128(dst, src) => word::copy::<16>(slots, dst, src),
                    Op::Publish { dst, src, kind } => {
                        registers[dst as usize] = Some(kind.native(slots, src).into())
                    }
                    Op::Drop => {}
                    Op::Binary {
                        dst,
                        lhs,
                        rhs,
                        op,
                        run,
                        prefix,
                    } => {
                        if prefix != 0 && operations.nth(usize::from(prefix - 1)).is_none() {
                            // Only infallible loads fit. Their temporaries cannot escape this
                            // terminating invocation. Report the first instruction over budget.
                            break;
                        }
                        run(op, slots, dst, lhs, rhs).map_err(|message| {
                            *steps += index + usize::from(prefix) + 1;
                            BytecodeError::new(
                                message,
                                function.instructions[pc + usize::from(prefix)].span,
                            )
                        })?;
                    }
                    Op::MixedBinary(result) => {
                        self.mixed_binary(function, pc, result, slots, registers)
                            .inspect_err(|_| *steps += index + 1)?;
                    }
                    Op::Jump(target) => {
                        *steps += index + 1;
                        next = target as usize;
                        continue 'blocks;
                    }
                    Op::Branch { condition, yes, no } => {
                        *steps += index + 1;
                        next = if slots[condition as usize] != 0 {
                            yes
                        } else {
                            no
                        } as usize;
                        continue 'blocks;
                    }
                    Op::Return { src, kind } => {
                        *steps += index + 1;
                        return Ok(Some((kind.native(slots, src).into(), span())));
                    }
                    Op::Unreachable => unreachable!("verified scalar control flow"),
                }
            }
            // The proof requires a terminator on every reachable path.
            *steps = limit.saturating_add(1);
            return Err(super::vm::step_limit_error(
                limit,
                function.instructions[start + count].span,
            ));
        }
    }
}

fn result_kind(integer: IntegerType, operator: BinaryOp) -> Option<Kind> {
    if rils_builtins::binary_operator_contract(operator).is_some() {
        Some(Kind::Integer(integer))
    } else {
        rils_builtins::comparison_contract(operator)?;
        Some(Kind::Bool)
    }
}
