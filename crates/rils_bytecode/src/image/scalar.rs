//! Process-local execution plan for functions proven to use only owned Copy scalars.

use super::{BinaryOp, BytecodeError, BytecodeFunction, Span, Type, Value};
use rils_execution::value::{NativeObject, native_bool, native_unit};
use rils_stdlib::{
    arithmetic::{ArithmeticResult, PrimitiveArithmetic},
    stdlib::integer::Number,
};

mod proof;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    I32,
    Bool,
    Unit,
}

impl Kind {
    fn from_type(ty: &Type) -> Option<Self> {
        match ty {
            Type::Integer(super::IntegerType::I32) => Some(Self::I32),
            Type::Bool => Some(Self::Bool),
            Type::Unit => Some(Self::Unit),
            _ => None,
        }
    }

    fn native(self, word: i32) -> NativeObject {
        match self {
            Self::I32 => crate::numeric::native_i32(word),
            Self::Bool => native_bool(word != 0),
            Self::Unit => native_unit(),
        }
    }

    fn argument(self, value: &Value) -> Option<i32> {
        let Value::Native(object) = value else {
            return None;
        };
        // Hosts can supply their own descriptor for the same language type.
        // Only the standard descriptor guarantees these exact Copy semantics.
        if !std::ptr::eq(object.descriptor(), self.native(0).descriptor()) {
            return None;
        }
        match self {
            Self::I32 => object.with::<Number<i32>, _>(|v| v.0).ok(),
            Self::Bool => object.with::<bool, _>(|v| i32::from(*v)).ok(),
            Self::Unit => Some(0),
        }
    }
}

// PCs correspond one-to-one with verified image instructions, including drops.
#[derive(Clone, Copy)]
enum Op {
    Unreachable,
    Immediate {
        dst: u32,
        word: i32,
    },
    Copy {
        dst: u32,
        src: u32,
    },
    Drop,
    Binary {
        dst: u32,
        lhs: u32,
        rhs: u32,
        op: BinaryOp,
    },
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

pub(super) struct ScalarPlan {
    parameters: Box<[Kind]>,
    operations: Box<[Op]>,
}

impl ScalarPlan {
    pub(super) fn frame(
        &self,
        function: &BytecodeFunction,
        arguments: &[Value],
    ) -> Option<Box<[i32]>> {
        if self.parameters.len() != arguments.len() {
            return None;
        }
        let mut slots = vec![0; function.register_count + function.local_count].into_boxed_slice();
        for ((slot, &kind), value) in slots[function.register_count..]
            .iter_mut()
            .zip(&self.parameters)
            .zip(arguments)
        {
            *slot = kind.argument(value)?;
        }
        Some(slots)
    }

    pub(super) fn execute(
        &self,
        function: &BytecodeFunction,
        slots: &mut [i32],
        steps: &mut usize,
        limit: usize,
    ) -> Result<(Value, Span), BytecodeError> {
        let mut pc = 0;
        loop {
            let span = || function.instructions[pc].span;
            super::vm::charge_step(steps, limit, span)?;
            match self.operations[pc] {
                Op::Immediate { dst, word } => slots[dst as usize] = word,
                Op::Copy { dst, src } => slots[dst as usize] = slots[src as usize],
                Op::Drop => {}
                Op::Binary { dst, lhs, rhs, op } => {
                    let result = Number(slots[lhs as usize])
                        .binary(op, Number(slots[rhs as usize]))
                        .map_err(|message| BytecodeError::new(message, span()))?;
                    slots[dst as usize] = match result {
                        ArithmeticResult::Number(value) => value.0,
                        ArithmeticResult::Bool(value) => i32::from(value),
                    };
                }
                Op::Jump(target) => {
                    pc = target as usize;
                    continue;
                }
                Op::Branch { condition, yes, no } => {
                    pc = if slots[condition as usize] != 0 {
                        yes
                    } else {
                        no
                    } as usize;
                    continue;
                }
                Op::Return { src, kind } => {
                    return Ok((kind.native(slots[src as usize]).into(), span()));
                }
                Op::Unreachable => {
                    return Err(BytecodeError::new("unreachable scalar instruction", span()));
                }
            }
            pc += 1;
        }
    }
}
