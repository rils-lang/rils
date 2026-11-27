//! Definite scalar type and initialization at each reachable block entry.

use super::{Kind, Op, ScalarPlan};
use crate::image::{BytecodeFunction, Constant, Instruction, IntegerType};
use std::collections::{HashMap, hash_map::Entry};

type State = Vec<Option<Kind>>;

impl ScalarPlan {
    /// Called only after structural verification has checked every slot and jump.
    pub(in crate::image) fn verify(function: &BytecodeFunction) -> Option<Self> {
        if function.capture_count != 0 {
            return None;
        }
        let parameters = function
            .parameter_types
            .iter()
            .map(|ty| Kind::from_type(ty.as_ref()?))
            .collect::<Option<Box<[_]>>>()?;
        let count = function.instructions.len();
        let slots = function.register_count.checked_add(function.local_count)?;
        // Bound both temporary states and fixed-point work on large or dense CFGs.
        // Exhaustion selects the ordinary VM, including for valid large functions.
        let mut budget = count.saturating_mul(64).clamp(1024, 1 << 20);
        budget = budget.checked_sub(count)?.checked_sub(slots)?;
        let mut leaders = vec![false; count];
        leaders[0] = true;
        for op in &function.instructions {
            match op.instruction {
                Instruction::Jump { target } => leaders[target] = true,
                Instruction::Branch {
                    then_target,
                    else_target,
                    ..
                } => {
                    leaders[then_target] = true;
                    leaders[else_target] = true;
                }
                _ => {}
            }
        }
        let mut entry = vec![None; slots];
        for (slot, &kind) in entry[function.register_count..].iter_mut().zip(&parameters) {
            *slot = Some(kind);
        }
        let mut entries = HashMap::from([(0, entry)]);
        let mut pending = vec![0];
        let mut operations = vec![Op::Unreachable; count];
        while let Some(start) = pending.pop() {
            budget = budget.checked_sub(slots)?;
            let mut state = entries[&start].clone();
            let mut pc = start;
            loop {
                budget = budget.checked_sub(1)?;
                let op = lower(
                    function,
                    &mut state,
                    &function.instructions.get(pc)?.instruction,
                )?;
                operations[pc] = op;
                let mut edge = |target: usize| -> Option<()> {
                    budget = budget.checked_sub(slots)?;
                    if merge(&mut entries, target, &state) {
                        pending.push(target);
                    }
                    Some(())
                };
                match op {
                    Op::Jump(target) => edge(target as usize)?,
                    Op::Branch { yes, no, .. } => {
                        edge(yes as usize)?;
                        edge(no as usize)?;
                    }
                    Op::Return { .. } => {}
                    _ => {
                        pc += 1;
                        if !*leaders.get(pc)? {
                            continue;
                        }
                        edge(pc)?;
                    }
                }
                break;
            }
        }
        Some(Self {
            parameters,
            operations: operations.into_boxed_slice(),
        })
    }
}

fn merge(entries: &mut HashMap<usize, State>, pc: usize, incoming: &[Option<Kind>]) -> bool {
    match entries.entry(pc) {
        Entry::Vacant(entry) => {
            entry.insert(incoming.to_vec());
            true
        }
        Entry::Occupied(mut entry) => {
            let mut changed = false;
            for (previous, new) in entry.get_mut().iter_mut().zip(incoming) {
                if previous.is_some() && previous != new {
                    *previous = None;
                    changed = true;
                }
            }
            changed
        }
    }
}

fn lower(
    function: &BytecodeFunction,
    state: &mut [Option<Kind>],
    instruction: &Instruction,
) -> Option<Op> {
    let local_slot = |local: usize| function.register_count + local;
    let copy = |dst: usize, src: usize| Op::Copy {
        dst: dst as u32,
        src: src as u32,
    };
    match *instruction {
        Instruction::LoadConstant {
            destination,
            constant,
        } => {
            let (kind, word) = match function.constants[constant] {
                Constant::I32(value) => (Kind::I32, value),
                Constant::Bool(value) => (Kind::Bool, i32::from(value)),
                Constant::Unit => (Kind::Unit, 0),
                _ => return None,
            };
            state[destination] = Some(kind);
            Some(Op::Immediate {
                dst: destination as u32,
                word,
            })
        }
        Instruction::TakeLocal { destination, local } => {
            let src = local_slot(local);
            state[destination] = Some(state[src]?);
            Some(copy(destination, src))
        }
        Instruction::InitLocal {
            local,
            source,
            ref type_annotation,
            module_slot: None,
        } => {
            let kind = state[source].take()?;
            if type_annotation
                .as_ref()
                .is_some_and(|ty| Kind::from_type(ty) != Some(kind))
            {
                return None;
            }
            let dst = local_slot(local);
            state[dst] = Some(kind);
            Some(copy(dst, source))
        }
        Instruction::StoreLocal { local, source } => {
            let dst = local_slot(local);
            let kind = state[source].take()?;
            (function.local_mutability[local] && state[dst] == Some(kind))
                .then(|| copy(dst, source))
        }
        Instruction::DropLocal { local } => {
            state[local_slot(local)] = None;
            Some(Op::Drop)
        }
        Instruction::Move {
            destination,
            source,
        } => {
            state[destination] = Some(state[source].take()?);
            Some(copy(destination, source))
        }
        Instruction::ApplyStorage {
            destination,
            source,
            ref expected,
        } => {
            let kind = state[source].take()?;
            if Kind::from_type(expected) != Some(kind) {
                return None;
            }
            state[destination] = Some(kind);
            Some(copy(destination, source))
        }
        Instruction::IntegerBinary {
            destination,
            left,
            operator,
            right,
            integer: IntegerType::I32,
        } => {
            if state[left].take()? != Kind::I32 || state[right].take()? != Kind::I32 {
                return None;
            }
            state[destination] = Some(
                if rils_builtins::binary_operator_contract(operator).is_some() {
                    Kind::I32
                } else {
                    rils_builtins::comparison_contract(operator)?;
                    Kind::Bool
                },
            );
            Some(Op::Binary {
                dst: destination as u32,
                lhs: left as u32,
                rhs: right as u32,
                op: operator,
            })
        }
        Instruction::Jump { target } => Some(Op::Jump(target as u32)),
        Instruction::Branch {
            condition,
            then_target,
            else_target,
        } if state[condition] == Some(Kind::Bool) => Some(Op::Branch {
            condition: condition as u32,
            yes: then_target as u32,
            no: else_target as u32,
        }),
        Instruction::Return { source } => {
            let kind = state[source].take()?;
            if function
                .return_type
                .as_ref()
                .is_some_and(|ty| Kind::from_type(ty) != Some(kind))
            {
                return None;
            }
            Some(Op::Return {
                src: source as u32,
                kind,
            })
        }
        _ => None,
    }
}
