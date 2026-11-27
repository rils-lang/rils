//! Cross between checked VM values and compact integer operands at a mixed operation.
use super::super::{Type, vm::frame::Bank};
use super::{
    BytecodeError, BytecodeFunction, Instruction, IntegerType, Kind, NO_SLOT, ScalarPlan, Value,
    word,
};

enum Operand {
    Compact(u32),
    Managed(Value),
}

impl Operand {
    fn load(&self, integer: IntegerType, slots: &mut [u8], scratch: u32) -> Option<u32> {
        match self {
            Self::Compact(offset) => Some(*offset),
            Self::Managed(Value::Native(object))
                if object.descriptor().rils_type() == &Type::Integer(integer) =>
            {
                word::store_integer(integer, object, slots, scratch)?;
                Some(scratch)
            }
            Self::Managed(_) => None,
        }
    }

    fn into_value(self, kind: Kind, slots: &[u8]) -> Value {
        match self {
            Self::Managed(value) => value,
            Self::Compact(offset) => kind.native(slots, offset).into(),
        }
    }
}

impl ScalarPlan {
    pub(super) fn mixed_binary(
        &self,
        function: &BytecodeFunction,
        pc: usize,
        result: Kind,
        slots: &mut [u8],
        registers: &mut Bank<Option<Value>>,
    ) -> Result<(), BytecodeError> {
        let item = &function.instructions[pc];
        let Instruction::IntegerBinary {
            destination,
            left,
            operator,
            right,
            integer,
        } = item.instruction
        else {
            unreachable!()
        };
        let mut take = |register: usize| {
            let offset = self.register_offsets[register];
            if offset == NO_SLOT {
                registers[register]
                    .take()
                    .map(Operand::Managed)
                    .ok_or_else(|| BytecodeError::new("read from an empty register", item.span))
            } else {
                Ok(Operand::Compact(offset))
            }
        };
        let left = take(left)?;
        let right = take(right)?;
        let dst = self.register_offsets[destination];
        let input = Kind::Integer(integer);
        let scratch = slots.len() as u32 - 2 * input.width().bytes() as u32;
        let error = |message| BytecodeError::new(message, item.span);
        if let (Some(lhs), Some(rhs)) = (
            left.load(integer, slots, scratch),
            right.load(integer, slots, scratch + input.width().bytes() as u32),
        ) {
            let output = if dst == NO_SLOT { scratch } else { dst };
            word::bind_binary(integer)(operator, slots, output, lhs, rhs).map_err(error)?;
            if dst == NO_SLOT {
                registers[destination] = Some(result.native(slots, output).into());
            }
        } else {
            // Custom host payloads and projected operands use the standard checked input mapping.
            let value = crate::numeric::integer_binary_typed(
                left.into_value(input, slots),
                integer,
                operator,
                right.into_value(input, slots),
            )
            .map_err(error)?;
            if dst == NO_SLOT {
                registers[destination] = Some(value);
            } else {
                result
                    .store_value(&value, slots, dst)
                    .expect("standard integer result matches its declaration");
            }
        }
        Ok(())
    }
}
