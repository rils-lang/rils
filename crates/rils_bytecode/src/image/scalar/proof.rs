//! Definite initialization and kind of compact slots at each reachable block entry.
use super::super::{BytecodeFunction, Instruction};
use super::placement::{managed_map, managed_slots};
use super::{Kind, NO_SLOT, Op, ScalarPlan, result_kind, word};
use std::collections::{HashMap, hash_map::Entry};

type State = Vec<Option<Kind>>;

impl ScalarPlan {
    /// Structural verification has already checked every slot, projection and jump.
    pub(in crate::image) fn verify(function: &BytecodeFunction) -> Option<Self> {
        let count = function.instructions.len();
        let slots = function.register_count.checked_add(function.local_count)?;
        // Bound temporary block states, generated offsets and fixed-point work.
        let mut budget = count.saturating_mul(64).clamp(1024, 1 << 20);
        budget = budget.checked_sub(count)?.checked_sub(slots)?;
        let managed = managed_slots(function, slots);
        let mut layout = Layout {
            function,
            managed: &managed,
            widths: vec![0; slots],
            scratch_width: 0,
        };
        let mut entry = vec![None; slots];
        let mut parameters = Vec::with_capacity(function.parameter_count);
        for (index, ty) in function.parameter_types.iter().enumerate() {
            let slot = function.register_count + function.capture_count + index;
            let binding = if managed[slot] {
                None
            } else {
                let kind = Kind::from_type(ty.as_ref()?)?;
                layout.define(&mut entry, slot, kind);
                Some((kind, slot as u32))
            };
            parameters.push(binding);
        }
        let mut leaders = vec![false; count];
        leaders[0] = true;
        for item in &function.instructions {
            match item.instruction {
                Instruction::Jump { target } => leaders[target] = true,
                Instruction::Branch {
                    then_target,
                    else_target,
                    ..
                }
                | Instruction::IteratorNext {
                    some_target: then_target,
                    none_target: else_target,
                    ..
                } => {
                    leaders[then_target] = true;
                    leaders[else_target] = true;
                }
                _ => {}
            }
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
                let instruction = &function.instructions.get(pc)?.instruction;
                operations[pc] = layout.lower(&mut state, instruction)?;
                let mut edge = |target: usize| -> Option<()> {
                    budget = budget.checked_sub(slots)?;
                    if merge(&mut entries, target, &state) {
                        pending.push(target);
                    }
                    Some(())
                };
                match *instruction {
                    Instruction::Jump { target } => edge(target)?,
                    Instruction::Branch {
                        then_target,
                        else_target,
                        ..
                    }
                    | Instruction::IteratorNext {
                        some_target: then_target,
                        none_target: else_target,
                        ..
                    } => {
                        edge(then_target)?;
                        edge(else_target)?;
                    }
                    Instruction::Return { .. } | Instruction::MatchFail => {}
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
        if operations
            .iter()
            .all(|op| matches!(op, Op::General | Op::Drop | Op::Jump(_) | Op::Unreachable))
        {
            return None;
        }
        let mut bytes = 0;
        let mut offsets = vec![NO_SLOT; slots];
        for (index, width) in layout.widths.into_iter().enumerate() {
            if !managed[index] {
                // Byte loads also support unaligned fields; no padding is necessary.
                offsets[index] = u32::try_from(bytes).ok()?;
                bytes += width;
            }
        }
        for op in &mut operations {
            op.bind_offsets(&offsets);
        }
        let literal_offset = bytes;
        let literals = super::operands::bind_inputs(function, &mut operations, literal_offset);
        bytes += literals.len() + 2 * layout.scratch_width;
        for (_, slot) in parameters.iter_mut().flatten() {
            *slot = offsets[*slot as usize];
        }
        // Only mixed arithmetic needs to look up a register's byte offset at run time.
        offsets.truncate(if layout.scratch_width == 0 {
            0
        } else {
            function.register_count
        });
        Some(Self {
            parameters: parameters.into(),
            operations: operations.into(),
            bytes,
            literals,
            literal_offset,
            register_offsets: offsets.into(),
            managed_registers: managed_map(&managed[..function.register_count]),
            managed_locals: managed_map(&managed[function.register_count..]),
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

struct Layout<'a> {
    function: &'a BytecodeFunction,
    managed: &'a [bool],
    widths: Vec<usize>,
    scratch_width: usize,
}

impl Layout<'_> {
    fn define(&mut self, state: &mut [Option<Kind>], dst: usize, kind: Kind) {
        state[dst] = Some(kind);
        self.widths[dst] = self.widths[dst].max(kind.width().bytes());
    }

    fn copy(&mut self, state: &mut [Option<Kind>], dst: usize, src: usize, kind: Kind) -> Op {
        if self.managed[dst] {
            return Op::Publish {
                dst: dst as u32,
                src: src as u32,
                kind,
            };
        }
        self.define(state, dst, kind);
        kind.width().copy(dst as u32, src as u32)
    }

    fn lower(&mut self, state: &mut [Option<Kind>], instruction: &Instruction) -> Option<Op> {
        use Instruction::*;
        let local_slot = |index| self.function.register_count + index;
        match *instruction {
            LoadConstant {
                destination,
                constant,
            } if !self.managed[destination] => {
                let (kind, bits) = word::literal(&self.function.constants[constant])?;
                self.define(state, destination, kind);
                let dst = destination as u32;
                let width = kind.width();
                Some(if width.bytes() <= 4 || bits <= u128::from(u32::MAX) {
                    width.immediate(dst, bits as u32)
                } else {
                    Op::WideLiteral {
                        dst,
                        constant: constant as u32,
                        width,
                    }
                })
            }
            TakeLocal { destination, local } if !self.managed[local_slot(local)] => {
                let src = local_slot(local);
                Some(self.copy(state, destination, src, state[src]?))
            }
            InitLocal {
                local,
                source,
                ref type_annotation,
                module_slot: None,
            } if !self.managed[local_slot(local)] => {
                let kind = state[source].take()?;
                if type_annotation
                    .as_ref()
                    .is_some_and(|ty| Kind::from_type(ty) != Some(kind))
                {
                    return None;
                }
                Some(self.copy(state, local_slot(local), source, kind))
            }
            StoreLocal { local, source } if !self.managed[local_slot(local)] => {
                let kind = state[source].take()?;
                let dst = local_slot(local);
                (self.function.local_mutability[local] && state[dst] == Some(kind))
                    .then(|| self.copy(state, dst, source, kind))
            }
            DropLocal { local } if !self.managed[local_slot(local)] => {
                state[local_slot(local)] = None;
                Some(Op::Drop)
            }
            Move {
                destination,
                source,
            }
            | ApplyStorage {
                destination,
                source,
                ..
            } if !self.managed[source] => {
                let kind = state[source].take()?;
                if let ApplyStorage { expected, .. } = instruction
                    && Kind::from_type(expected) != Some(kind)
                {
                    return None;
                }
                Some(self.copy(state, destination, source, kind))
            }
            IntegerBinary {
                destination,
                left,
                operator,
                right,
                integer,
            } => {
                let result = result_kind(integer, operator)?;
                for input in [left, right] {
                    if !self.managed[input] && state[input].take()? != Kind::Integer(integer) {
                        return None;
                    }
                }
                if !self.managed[destination] {
                    self.define(state, destination, result);
                }
                Some(
                    if self.managed[left] && self.managed[right] && self.managed[destination] {
                        Op::General
                    } else if self.managed[left] || self.managed[right] || self.managed[destination]
                    {
                        self.scratch_width = self
                            .scratch_width
                            .max(Kind::Integer(integer).width().bytes());
                        Op::MixedBinary(result)
                    } else {
                        Op::Binary {
                            dst: destination as u32,
                            lhs: left as u32,
                            rhs: right as u32,
                            op: operator,
                            run: word::bind_binary(integer),
                            prefix: 0,
                        }
                    },
                )
            }
            Jump { target } => Some(Op::Jump(target as u32)),
            Branch {
                condition,
                then_target,
                else_target,
            } if !self.managed[condition] => {
                (state[condition]? == Kind::Bool).then_some(Op::Branch {
                    condition: condition as u32,
                    yes: then_target as u32,
                    no: else_target as u32,
                })
            }
            Return { source } if !self.managed[source] => {
                let kind = state[source].take()?;
                if self
                    .function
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
            _ => Some(Op::General),
        }
    }
}
