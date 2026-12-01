//! Verified scalars occupy their payload width in a process-local byte buffer.
use super::super::{BinaryOp, Constant, IntegerType, Type, Value};
use rils_execution::value::{NativeObject, native_bool, native_unit};
use rils_stdlib::{
    arithmetic::{ArithmeticResult, PrimitiveArithmetic},
    stdlib::integer::Number,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Integer(IntegerType),
    Bool,
    Unit,
}

#[derive(Clone, Copy)]
pub(super) enum Width {
    Empty,
    Byte,
    Half,
    Word,
    Double,
    Quad,
}

#[inline(always)]
fn read<const N: usize>(slots: &[u8], offset: u32) -> [u8; N] {
    let start = offset as usize;
    slots[start..start + N].try_into().unwrap()
}

#[inline(always)]
pub(super) fn write<const N: usize>(slots: &mut [u8], offset: u32, bytes: [u8; N]) {
    let start = offset as usize;
    slots[start..start + N].copy_from_slice(&bytes);
}

#[inline(always)]
pub(super) fn copy<const N: usize>(slots: &mut [u8], dst: u32, src: u32) {
    write(slots, dst, read::<N>(slots, src));
}

impl Width {
    pub(super) fn bytes(self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Byte => 1,
            Self::Half => 2,
            Self::Word => 4,
            Self::Double => 8,
            Self::Quad => 16,
        }
    }

    pub(super) fn copy(self, dst: u32, src: u32) -> super::Op {
        use super::Op;
        match self {
            Self::Empty => Op::Drop,
            Self::Byte => Op::Copy8(dst, src),
            Self::Half => Op::Copy16(dst, src),
            Self::Word => Op::Copy32(dst, src),
            Self::Double => Op::Copy64(dst, src),
            Self::Quad => Op::Copy128(dst, src),
        }
    }

    pub(super) fn immediate(self, dst: u32, bits: u32) -> super::Op {
        use super::Op;
        match self {
            Self::Empty => Op::Drop,
            Self::Byte => Op::Immediate8(dst, bits as u8),
            Self::Half => Op::Immediate16(dst, bits as u16),
            Self::Word => Op::Immediate32(dst, bits),
            Self::Double => Op::Immediate64(dst, bits),
            Self::Quad => Op::Immediate128(dst, bits),
        }
    }

    pub(super) fn write_bits(self, slots: &mut [u8], dst: u32, bits: u128) {
        match self {
            Self::Empty => {}
            Self::Byte => slots[dst as usize] = bits as u8,
            Self::Half => write(slots, dst, (bits as u16).to_le_bytes()),
            Self::Word => write(slots, dst, (bits as u32).to_le_bytes()),
            Self::Double => write(slots, dst, (bits as u64).to_le_bytes()),
            Self::Quad => write(slots, dst, bits.to_le_bytes()),
        }
    }
}

impl Kind {
    pub(super) fn from_type(ty: &Type) -> Option<Self> {
        match ty {
            Type::Integer(ty) => Some(Self::Integer(*ty)),
            Type::Bool => Some(Self::Bool),
            Type::Unit => Some(Self::Unit),
            _ => None,
        }
    }

    pub(super) fn width(self) -> Width {
        match self {
            Self::Unit => Width::Empty,
            Self::Bool => Width::Byte,
            Self::Integer(integer) => match integer.bits() {
                8 => Width::Byte,
                16 => Width::Half,
                32 => Width::Word,
                64 => Width::Double,
                128 => Width::Quad,
                _ => unreachable!("unsupported integer width"),
            },
        }
    }

    pub(super) fn native(self, slots: &[u8], offset: u32) -> NativeObject {
        match self {
            Self::Unit => native_unit(),
            Self::Bool => native_bool(slots[offset as usize] != 0),
            Self::Integer(integer) => native_integer(integer, slots, offset),
        }
    }

    pub(super) fn store_value(self, value: &Value, slots: &mut [u8], offset: u32) -> Option<()> {
        let Value::Native(object) = value else {
            return None;
        };
        // A host may use a different payload or Copy policy for the same language type.
        if !std::ptr::eq(object.descriptor(), self.native(&[0; 16], 0).descriptor()) {
            return None;
        }
        match self {
            Self::Unit => Some(()),
            Self::Bool => object
                .with::<bool, _>(|v| slots[offset as usize] = u8::from(*v))
                .ok(),
            Self::Integer(integer) => store_integer(integer, object, slots, offset),
        }
    }
}

pub(super) type Binary = fn(BinaryOp, &mut [u8], u32, u32, u32) -> Result<(), String>;

macro_rules! integer_operations {
    ($(($variant:ident, $ty:ty, $native:ident)),*) => {
        pub(super) fn literal(constant: &Constant) -> Option<(Kind, u128)> {
            match *constant {
                $(Constant::$variant(value) => {
                    Some((Kind::Integer(IntegerType::$variant), value as u128))
                },)*
                Constant::Unit => Some((Kind::Unit, 0)),
                Constant::Bool(value) => Some((Kind::Bool, u128::from(value))),
                _ => None,
            }
        }

        fn native_integer(integer: IntegerType, slots: &[u8], offset: u32) -> NativeObject {
            match integer {
                $(IntegerType::$variant => {
                    crate::numeric::$native(<$ty>::from_le_bytes(read(slots, offset)))
                },)*
            }
        }

        pub(super) fn store_integer(
            integer: IntegerType, object: &NativeObject, slots: &mut [u8], offset: u32,
        ) -> Option<()> {
            match integer {
                $(IntegerType::$variant => object
                    .with::<Number<$ty>, _>(|v| write(slots, offset, v.0.to_le_bytes()))
                    .ok(),)*
            }
        }

        pub(super) fn bind_binary(integer: IntegerType) -> Binary {
            match integer {
                $(IntegerType::$variant => |op, slots, dst, lhs, rhs| {
                    let left = Number(<$ty>::from_le_bytes(read(slots, lhs)));
                    let right = Number(<$ty>::from_le_bytes(read(slots, rhs)));
                    match left.binary(op, right)? {
                        ArithmeticResult::Number(value) => write(slots, dst, value.0.to_le_bytes()),
                        ArithmeticResult::Bool(value) => slots[dst as usize] = u8::from(value),
                    }
                    Ok(())
                },)*
            }
        }
    };
}

rils_stdlib::with_integer_primitives!(integer_operations);
