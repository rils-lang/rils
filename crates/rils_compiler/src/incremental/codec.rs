//! Explicit, bounds-checked binary codec for persistent Tier 2 `FunctionUnitCache` files (`.rilsmir`).

use std::collections::HashMap;

use rils_frontend::{
    constant_data::Scalar,
    semantic::CallableKind,
    source::{ExprId, SourceId, Span},
};

use crate::{
    ast::{BinaryOp, UnaryOp},
    hir::{FieldAccess, FunctionId, NumericUnaryKind, TypeId},
    mir::{
        BasicBlock, MirFunction, MirInstruction, MirPlace, MirProjection, MirTerminator,
        SpannedInstruction, SpannedTerminator,
    },
    types::{FloatType, FunctionSignature, IntegerType, Type},
};

use super::{
    CachedMirUnit, FunctionSideEffects, FunctionUnitCache, INCREMENTAL_COMPILER_SCHEMA_VERSION,
};

const MAGIC: &[u8; 8] = b"RILSMIR\0";
const CODEC_VERSION: u32 = 1;
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
const MAX_UNITS: usize = 65_536;
const MAX_COLLECTION: usize = 1_000_000;
const MAX_STRING_BYTES: usize = 1_048_576;
const MAX_TYPE_DEPTH: usize = 128;

pub(crate) fn encode_cache(cache: &FunctionUnitCache) -> Result<Vec<u8>, String> {
    let mut payload = Vec::new();
    let mut w = Writer { buf: &mut payload };

    let mut entries: Vec<(&u128, &CachedMirUnit)> = cache.units.iter().collect();
    entries.sort_unstable_by_key(|(k, _)| **k);
    w.write_usize(entries.len())?;
    for (key, unit) in entries {
        w.write_u128(*key);
        w.write_unit(unit)?;
    }

    if payload.len() > MAX_CACHE_BYTES {
        return Err("serialized MIR cache exceeds maximum size".into());
    }

    let mut out = Vec::with_capacity(25 + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&CODEC_VERSION.to_le_bytes());
    out.extend_from_slice(&INCREMENTAL_COMPILER_SCHEMA_VERSION.to_le_bytes());
    out.push(usize::BITS as u8);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32(&payload).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

pub(crate) fn decode_cache(bytes: &[u8]) -> Result<FunctionUnitCache, String> {
    if bytes.len() < 25 || bytes.len() > MAX_CACHE_BYTES + 25 {
        return Err("invalid MIR cache size".into());
    }
    if &bytes[0..8] != MAGIC {
        return Err("invalid MIR cache magic".into());
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    if version != CODEC_VERSION {
        return Err(format!("unsupported MIR cache codec version {version}"));
    }
    let schema = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    if schema != INCREMENTAL_COMPILER_SCHEMA_VERSION {
        return Err(format!("incompatible MIR cache schema version {schema}"));
    }
    if bytes[16] != usize::BITS as u8 {
        return Err("incompatible MIR cache pointer width".into());
    }
    let payload_len = u32::from_le_bytes(bytes[17..21].try_into().unwrap()) as usize;
    let expected_crc = u32::from_le_bytes(bytes[21..25].try_into().unwrap());
    let payload = &bytes[25..];
    if payload.len() != payload_len {
        return Err("truncated MIR cache payload".into());
    }
    if crc32(payload) != expected_crc {
        return Err("MIR cache CRC32 mismatch".into());
    }

    let mut r = Reader {
        bytes: payload,
        pos: 0,
    };
    let count = r.read_count(MAX_UNITS)?;
    let mut units = HashMap::with_capacity(count);
    for _ in 0..count {
        let key = r.read_u128()?;
        let unit = r.read_unit()?;
        units.insert(key, unit);
    }
    if r.pos != r.bytes.len() {
        return Err("trailing bytes in MIR cache".into());
    }
    Ok(FunctionUnitCache { units })
}

struct Writer<'a> {
    buf: &'a mut Vec<u8>,
}

impl Writer<'_> {
    fn write_u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn write_bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }
    fn write_u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn write_u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn write_u128(&mut self, v: u128) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn write_usize(&mut self, v: usize) -> Result<(), String> {
        let v = u32::try_from(v).map_err(|_| "count exceeds u32".to_owned())?;
        self.write_u32(v);
        Ok(())
    }
    fn write_str(&mut self, s: &str) -> Result<(), String> {
        if s.len() > MAX_STRING_BYTES {
            return Err("string exceeds maximum MIR cache length".into());
        }
        self.write_usize(s.len())?;
        self.buf.extend_from_slice(s.as_bytes());
        Ok(())
    }
    fn write_span(&mut self, span: Span) -> Result<(), String> {
        self.write_u32(span.source.0);
        self.write_usize(span.start)?;
        self.write_usize(span.end)
    }
    fn write_callable_kind(&mut self, kind: CallableKind) {
        self.write_u8(match kind {
            CallableKind::Once => 1,
            CallableKind::Mut => 2,
            CallableKind::Shared => 3,
        });
    }
    fn write_opt_callable_kind(&mut self, kind: Option<CallableKind>) {
        match kind {
            None => self.write_u8(0),
            Some(k) => self.write_callable_kind(k),
        }
    }
    fn write_int_type(&mut self, ty: IntegerType) {
        self.write_u8(match ty {
            IntegerType::I8 => 0,
            IntegerType::I16 => 1,
            IntegerType::I32 => 2,
            IntegerType::I64 => 3,
            IntegerType::I128 => 4,
            IntegerType::Isize => 5,
            IntegerType::U8 => 6,
            IntegerType::U16 => 7,
            IntegerType::U32 => 8,
            IntegerType::U64 => 9,
            IntegerType::U128 => 10,
            IntegerType::Usize => 11,
        });
    }
    fn write_float_type(&mut self, ty: FloatType) {
        self.write_u8(match ty {
            FloatType::F32 => 0,
            FloatType::F64 => 1,
        });
    }
    fn write_type(&mut self, ty: &Type, depth: usize) -> Result<(), String> {
        if depth > MAX_TYPE_DEPTH {
            return Err("type nesting depth exceeds limit".into());
        }
        match ty {
            Type::Unit => self.write_u8(0),
            Type::Bool => self.write_u8(1),
            Type::Integer(i) => {
                self.write_u8(2);
                self.write_int_type(*i);
            }
            Type::Float(f) => {
                self.write_u8(3);
                self.write_float_type(*f);
            }
            Type::IntegerVariable(span) => {
                self.write_u8(4);
                self.write_span(*span)?;
            }
            Type::FloatVariable(span) => {
                self.write_u8(5);
                self.write_span(*span)?;
            }
            Type::IntegerInference(id) => {
                self.write_u8(6);
                self.write_u32(id.source.0);
                self.write_u32(id.local);
            }
            Type::FloatInference(id) => {
                self.write_u8(7);
                self.write_u32(id.source.0);
                self.write_u32(id.local);
            }
            Type::Char => self.write_u8(8),
            Type::String => self.write_u8(9),
            Type::Str => self.write_u8(10),
            Type::Tuple(items) => {
                self.write_u8(11);
                self.write_usize(items.len())?;
                for item in items {
                    self.write_type(item, depth + 1)?;
                }
            }
            Type::Array { element, length } => {
                self.write_u8(12);
                self.write_type(element, depth + 1)?;
                self.write_u64(*length as u64);
            }
            Type::ArrayParameter { element, length } => {
                self.write_u8(13);
                self.write_type(element, depth + 1)?;
                self.write_str(length)?;
            }
            Type::ConstUsize(n) => {
                self.write_u8(14);
                self.write_u64(*n as u64);
            }
            Type::Slice(inner) => {
                self.write_u8(15);
                self.write_type(inner, depth + 1)?;
            }
            Type::Reference { mutable, inner } => {
                self.write_u8(16);
                self.write_bool(*mutable);
                self.write_type(inner, depth + 1)?;
            }
            Type::Function {
                parameters,
                return_type,
            } => {
                self.write_u8(17);
                match parameters {
                    None => self.write_bool(false),
                    Some(params) => {
                        self.write_bool(true);
                        self.write_usize(params.len())?;
                        for p in params {
                            self.write_type(p, depth + 1)?;
                        }
                    }
                }
                self.write_type(return_type, depth + 1)?;
            }
            Type::Option(inner) => {
                self.write_u8(18);
                self.write_type(inner, depth + 1)?;
            }
            Type::Result(ok, err) => {
                self.write_u8(19);
                self.write_type(ok, depth + 1)?;
                self.write_type(err, depth + 1)?;
            }
            Type::Named { name, arguments } => {
                self.write_u8(20);
                self.write_str(name)?;
                self.write_usize(arguments.len())?;
                for a in arguments {
                    self.write_type(a, depth + 1)?;
                }
            }
            Type::Associated {
                base,
                trait_name,
                trait_arguments,
                name,
                arguments,
            } => {
                self.write_u8(21);
                self.write_type(base, depth + 1)?;
                match trait_name {
                    None => self.write_bool(false),
                    Some(tn) => {
                        self.write_bool(true);
                        self.write_str(tn)?;
                    }
                }
                self.write_usize(trait_arguments.len())?;
                for a in trait_arguments {
                    self.write_type(a, depth + 1)?;
                }
                self.write_str(name)?;
                self.write_usize(arguments.len())?;
                for a in arguments {
                    self.write_type(a, depth + 1)?;
                }
            }
            Type::Variable(name) => {
                self.write_u8(22);
                self.write_str(name)?;
            }
            Type::BoundVariable { name, bounds } => {
                self.write_u8(23);
                self.write_str(name)?;
                self.write_usize(bounds.len())?;
                for b in bounds {
                    self.write_type(b, depth + 1)?;
                }
            }
            Type::Unknown => self.write_u8(24),
            Type::ConstrainedTrait {
                name,
                arguments,
                bindings,
            } => {
                self.write_u8(25);
                self.write_str(name)?;
                self.write_usize(arguments.len())?;
                for a in arguments {
                    self.write_type(a, depth + 1)?;
                }
                self.write_usize(bindings.len())?;
                for (assoc, value) in bindings {
                    self.write_str(assoc)?;
                    self.write_type(value, depth + 1)?;
                }
            }
        }
        Ok(())
    }
    fn write_signature(&mut self, sig: &FunctionSignature) -> Result<(), String> {
        match &sig.parameters {
            None => self.write_bool(false),
            Some(params) => {
                self.write_bool(true);
                self.write_usize(params.len())?;
                for p in params {
                    self.write_type(p, 0)?;
                }
            }
        }
        self.write_type(&sig.return_type, 0)
    }
    fn write_scalar(&mut self, scalar: &Scalar) -> Result<(), String> {
        match scalar {
            Scalar::Unit => self.write_u8(0),
            Scalar::Bool(v) => {
                self.write_u8(1);
                self.write_bool(*v);
            }
            Scalar::I8(v) => {
                self.write_u8(2);
                self.write_u8(*v as u8);
            }
            Scalar::I16(v) => {
                self.write_u8(3);
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
            Scalar::I32(v) => {
                self.write_u8(4);
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
            Scalar::I64(v) => {
                self.write_u8(5);
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
            Scalar::I128(v) => {
                self.write_u8(6);
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
            Scalar::Isize(v) => {
                self.write_u8(7);
                self.buf.extend_from_slice(&(*v as i64).to_le_bytes());
            }
            Scalar::U8(v) => {
                self.write_u8(8);
                self.write_u8(*v);
            }
            Scalar::U16(v) => {
                self.write_u8(9);
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
            Scalar::U32(v) => {
                self.write_u8(10);
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
            Scalar::U64(v) => {
                self.write_u8(11);
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
            Scalar::U128(v) => {
                self.write_u8(12);
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
            Scalar::Usize(v) => {
                self.write_u8(13);
                self.write_u64(*v as u64);
            }
            Scalar::F32(v) => {
                self.write_u8(14);
                self.buf.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            Scalar::F64(v) => {
                self.write_u8(15);
                self.buf.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            Scalar::Char(v) => {
                self.write_u8(16);
                self.write_u32(*v as u32);
            }
            Scalar::String(s) => {
                self.write_u8(17);
                self.write_str(s)?;
            }
        }
        Ok(())
    }
    fn write_unary_op(&mut self, op: UnaryOp) {
        self.write_u8(match op {
            UnaryOp::Negate => 0,
            UnaryOp::Not => 1,
            UnaryOp::Dereference => 2,
        });
    }
    fn write_binary_op(&mut self, op: BinaryOp) {
        self.write_u8(match op {
            BinaryOp::Add => 0,
            BinaryOp::Subtract => 1,
            BinaryOp::Multiply => 2,
            BinaryOp::Divide => 3,
            BinaryOp::Remainder => 4,
            BinaryOp::Equal => 5,
            BinaryOp::NotEqual => 6,
            BinaryOp::Greater => 7,
            BinaryOp::GreaterEqual => 8,
            BinaryOp::Less => 9,
            BinaryOp::LessEqual => 10,
            BinaryOp::BitAnd => 11,
            BinaryOp::BitOr => 12,
            BinaryOp::BitXor => 13,
            BinaryOp::ShiftLeft => 14,
            BinaryOp::ShiftRight => 15,
        });
    }
    fn write_place(&mut self, place: &MirPlace) -> Result<(), String> {
        self.write_usize(place.local)?;
        self.write_usize(place.projections.len())?;
        for proj in &place.projections {
            match proj {
                MirProjection::Field(name) => {
                    self.write_u8(0);
                    self.write_str(name)?;
                }
                MirProjection::RecordField { type_id, index } => {
                    self.write_u8(1);
                    self.write_usize(*type_id)?;
                    self.write_usize(*index)?;
                }
                MirProjection::TupleField(idx) => {
                    self.write_u8(2);
                    self.write_usize(*idx)?;
                }
                MirProjection::Index(reg) => {
                    self.write_u8(3);
                    self.write_usize(*reg)?;
                }
                MirProjection::Deref => self.write_u8(4),
            }
        }
        Ok(())
    }
    fn write_instruction(&mut self, instr: &MirInstruction) -> Result<(), String> {
        match instr {
            MirInstruction::LoadConstant {
                destination,
                constant,
            } => {
                self.write_u8(0);
                self.write_usize(*destination)?;
                self.write_usize(*constant)?;
            }
            MirInstruction::LoadFunction {
                destination,
                function,
            } => {
                self.write_u8(1);
                self.write_usize(*destination)?;
                self.write_usize(*function)?;
            }
            MirInstruction::BindMethod {
                destination,
                function,
                receiver,
            } => {
                self.write_u8(2);
                self.write_usize(*destination)?;
                self.write_usize(*function)?;
                self.write_usize(*receiver)?;
            }
            MirInstruction::BorrowTemporary {
                destination,
                source,
                mutable,
            } => {
                self.write_u8(3);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_bool(*mutable);
            }
            MirInstruction::Reborrow {
                destination,
                source,
                mutable,
            } => {
                self.write_u8(4);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_bool(*mutable);
            }
            MirInstruction::CoerceStr {
                destination,
                source,
            } => {
                self.write_u8(5);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
            }
            MirInstruction::CoerceSlice {
                destination,
                source,
                mutable,
            } => {
                self.write_u8(6);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_bool(*mutable);
            }
            MirInstruction::CreateClosure {
                destination,
                function,
                captures,
            } => {
                self.write_u8(7);
                self.write_usize(*destination)?;
                self.write_usize(*function)?;
                self.write_usize(captures.len())?;
                for &c in captures {
                    self.write_usize(c)?;
                }
            }
            MirInstruction::TakeLocal { destination, local } => {
                self.write_u8(8);
                self.write_usize(*destination)?;
                self.write_usize(*local)?;
            }
            MirInstruction::TakePlace { destination, place } => {
                self.write_u8(9);
                self.write_usize(*destination)?;
                self.write_place(place)?;
            }
            MirInstruction::StoreLocal { local, source } => {
                self.write_u8(10);
                self.write_usize(*local)?;
                self.write_usize(*source)?;
            }
            MirInstruction::BindModuleLocal { local, slot } => {
                self.write_u8(11);
                self.write_usize(*local)?;
                self.write_usize(*slot)?;
            }
            MirInstruction::InitLocal {
                module_slot,
                local,
                source,
            } => {
                self.write_u8(12);
                match module_slot {
                    None => self.write_bool(false),
                    Some(slot) => {
                        self.write_bool(true);
                        self.write_usize(*slot)?;
                    }
                }
                self.write_usize(*local)?;
                self.write_usize(*source)?;
            }
            MirInstruction::DropLocal { local } => {
                self.write_u8(13);
                self.write_usize(*local)?;
            }
            MirInstruction::DropRegister { register } => {
                self.write_u8(14);
                self.write_usize(*register)?;
            }
            MirInstruction::BorrowLocal {
                destination,
                local,
                mutable,
            } => {
                self.write_u8(15);
                self.write_usize(*destination)?;
                self.write_usize(*local)?;
                self.write_bool(*mutable);
            }
            MirInstruction::BorrowPlace {
                destination,
                place,
                mutable,
            } => {
                self.write_u8(16);
                self.write_usize(*destination)?;
                self.write_place(place)?;
                self.write_bool(*mutable);
            }
            MirInstruction::Dereference {
                destination,
                source,
            } => {
                self.write_u8(17);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
            }
            MirInstruction::FollowReference {
                destination,
                source,
            } => {
                self.write_u8(18);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
            }
            MirInstruction::StoreDereference { reference, source } => {
                self.write_u8(19);
                self.write_usize(*reference)?;
                self.write_usize(*source)?;
            }
            MirInstruction::StorePlace { place, source } => {
                self.write_u8(20);
                self.write_place(place)?;
                self.write_usize(*source)?;
            }
            MirInstruction::IntoIterator {
                destination,
                source,
            } => {
                self.write_u8(21);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
            }
            MirInstruction::Unary {
                destination,
                operator,
                operand,
            } => {
                self.write_u8(22);
                self.write_usize(*destination)?;
                self.write_unary_op(*operator);
                self.write_usize(*operand)?;
            }
            MirInstruction::NumericUnary {
                destination,
                operator,
                operand,
                kind,
            } => {
                self.write_u8(23);
                self.write_usize(*destination)?;
                self.write_unary_op(*operator);
                self.write_usize(*operand)?;
                match kind {
                    NumericUnaryKind::Integer(i) => {
                        self.write_u8(0);
                        self.write_int_type(*i);
                    }
                    NumericUnaryKind::Float(f) => {
                        self.write_u8(1);
                        self.write_float_type(*f);
                    }
                    NumericUnaryKind::Bool => self.write_u8(2),
                }
            }
            MirInstruction::Cast {
                destination,
                source,
                from,
                target,
            } => {
                self.write_u8(24);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_int_type(*from);
                self.write_int_type(*target);
            }
            MirInstruction::Binary {
                destination,
                left,
                operator,
                right,
            } => {
                self.write_u8(25);
                self.write_usize(*destination)?;
                self.write_usize(*left)?;
                self.write_binary_op(*operator);
                self.write_usize(*right)?;
            }
            MirInstruction::IntegerBinary {
                destination,
                left,
                operator,
                right,
                integer,
            } => {
                self.write_u8(26);
                self.write_usize(*destination)?;
                self.write_usize(*left)?;
                self.write_binary_op(*operator);
                self.write_usize(*right)?;
                self.write_int_type(*integer);
            }
            MirInstruction::FloatBinary {
                destination,
                left,
                operator,
                right,
                float,
            } => {
                self.write_u8(27);
                self.write_usize(*destination)?;
                self.write_usize(*left)?;
                self.write_binary_op(*operator);
                self.write_usize(*right)?;
                self.write_float_type(*float);
            }
            MirInstruction::Call {
                destination,
                function,
                arguments,
            } => {
                self.write_u8(28);
                self.write_usize(*destination)?;
                self.write_usize(*function)?;
                self.write_usize(arguments.len())?;
                for &a in arguments {
                    self.write_usize(a)?;
                }
            }
            MirInstruction::CallValue {
                destination,
                callee,
                arguments,
            } => {
                self.write_u8(29);
                self.write_usize(*destination)?;
                self.write_usize(*callee)?;
                self.write_usize(arguments.len())?;
                for &a in arguments {
                    self.write_usize(a)?;
                }
            }
            MirInstruction::CallImport {
                destination,
                name,
                signature,
                capability,
                arguments,
            } => {
                self.write_u8(30);
                self.write_usize(*destination)?;
                self.write_str(name)?;
                self.write_signature(signature)?;
                self.write_str(capability)?;
                self.write_usize(arguments.len())?;
                for &a in arguments {
                    self.write_usize(a)?;
                }
            }
            MirInstruction::CallNative {
                destination,
                symbol,
                parameter_types,
                return_type,
                arguments,
            } => {
                self.write_u8(31);
                self.write_usize(*destination)?;
                self.write_str(symbol)?;
                self.write_usize(parameter_types.len())?;
                for pt in parameter_types {
                    self.write_type(pt, 0)?;
                }
                self.write_type(return_type, 0)?;
                self.write_usize(arguments.len())?;
                for &a in arguments {
                    self.write_usize(a)?;
                }
            }
            MirInstruction::ConstructRecord {
                destination,
                type_id,
                expected,
                variant,
                fields,
            } => {
                self.write_u8(32);
                self.write_usize(*destination)?;
                self.write_usize(*type_id)?;
                self.write_type(expected, 0)?;
                match variant {
                    None => self.write_bool(false),
                    Some(v) => {
                        self.write_bool(true);
                        self.write_str(v)?;
                    }
                }
                self.write_usize(fields.len())?;
                for (name, reg) in fields {
                    self.write_str(name)?;
                    self.write_usize(*reg)?;
                }
            }
            MirInstruction::ConstructTupleVariant {
                destination,
                type_id,
                expected,
                variant,
                fields,
            } => {
                self.write_u8(33);
                self.write_usize(*destination)?;
                self.write_usize(*type_id)?;
                self.write_type(expected, 0)?;
                self.write_str(variant)?;
                self.write_usize(fields.len())?;
                for &r in fields {
                    self.write_usize(r)?;
                }
            }
            MirInstruction::ConstructUnitVariant {
                destination,
                type_id,
                expected,
                variant,
            } => {
                self.write_u8(34);
                self.write_usize(*destination)?;
                self.write_usize(*type_id)?;
                self.write_type(expected, 0)?;
                self.write_str(variant)?;
            }
            MirInstruction::BuildTuple {
                expected,
                destination,
                elements,
            } => {
                self.write_u8(35);
                self.write_type(expected, 0)?;
                self.write_usize(*destination)?;
                self.write_usize(elements.len())?;
                for &e in elements {
                    self.write_usize(e)?;
                }
            }
            MirInstruction::BuildArray {
                expected,
                destination,
                elements,
            } => {
                self.write_u8(36);
                self.write_type(expected, 0)?;
                self.write_usize(*destination)?;
                self.write_usize(elements.len())?;
                for &e in elements {
                    self.write_usize(e)?;
                }
            }
            MirInstruction::BuildRepeatArray {
                expected,
                destination,
                value,
                count,
            } => {
                self.write_u8(37);
                self.write_type(expected, 0)?;
                self.write_usize(*destination)?;
                self.write_usize(*value)?;
                self.write_usize(*count)?;
            }
            MirInstruction::BuildRange {
                destination,
                start,
                end,
            } => {
                self.write_u8(38);
                self.write_usize(*destination)?;
                self.write_usize(*start)?;
                self.write_usize(*end)?;
            }
            MirInstruction::BuildOptionNone {
                destination,
                item_type,
            } => {
                self.write_u8(39);
                self.write_usize(*destination)?;
                self.write_type(item_type, 0)?;
            }
            MirInstruction::BuildOptionSome {
                destination,
                source,
                item_type,
            } => {
                self.write_u8(40);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_type(item_type, 0)?;
            }
            MirInstruction::BuildResultOk {
                destination,
                source,
                result_type,
            } => {
                self.write_u8(41);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_type(result_type, 0)?;
            }
            MirInstruction::BuildResultErr {
                destination,
                source,
                result_type,
            } => {
                self.write_u8(42);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_type(result_type, 0)?;
            }
            MirInstruction::TryResult {
                destination,
                source,
            } => {
                self.write_u8(43);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
            }
            MirInstruction::ReadTag {
                destination,
                source,
                type_id,
            } => {
                self.write_u8(44);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_usize(*type_id)?;
            }
            MirInstruction::ProjectField {
                destination,
                source,
                type_id,
                variant,
                field,
                access,
            } => {
                self.write_u8(45);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_usize(*type_id)?;
                match variant {
                    None => self.write_bool(false),
                    Some(v) => {
                        self.write_bool(true);
                        self.write_usize(*v)?;
                    }
                }
                self.write_usize(*field)?;
                self.write_u8(match access {
                    FieldAccess::BorrowShared => 0,
                    FieldAccess::BorrowMut => 1,
                    FieldAccess::Move => 2,
                });
            }
            MirInstruction::ProjectElement {
                destination,
                source,
                index,
                access,
            } => {
                self.write_u8(46);
                self.write_usize(*destination)?;
                self.write_usize(*source)?;
                self.write_usize(*index)?;
                self.write_u8(match access {
                    FieldAccess::BorrowShared => 0,
                    FieldAccess::BorrowMut => 1,
                    FieldAccess::Move => 2,
                });
            }
        }
        Ok(())
    }
    fn write_terminator(&mut self, term: &MirTerminator) -> Result<(), String> {
        match term {
            MirTerminator::Goto(b) => {
                self.write_u8(0);
                self.write_usize(*b)?;
            }
            MirTerminator::Branch {
                condition,
                then_block,
                else_block,
            } => {
                self.write_u8(1);
                self.write_usize(*condition)?;
                self.write_usize(*then_block)?;
                self.write_usize(*else_block)?;
            }
            MirTerminator::SwitchTag {
                tag,
                targets,
                default,
            } => {
                self.write_u8(2);
                self.write_usize(*tag)?;
                self.write_usize(targets.len())?;
                for &(disc, block) in targets {
                    self.write_u32(disc);
                    self.write_usize(block)?;
                }
                self.write_usize(*default)?;
            }
            MirTerminator::IteratorNext {
                iterator,
                destination,
                some_block,
                none_block,
            } => {
                self.write_u8(3);
                self.write_usize(*iterator)?;
                self.write_usize(*destination)?;
                self.write_usize(*some_block)?;
                self.write_usize(*none_block)?;
            }
            MirTerminator::MatchFail => self.write_u8(4),
            MirTerminator::Return(reg) => {
                self.write_u8(5);
                self.write_usize(*reg)?;
            }
        }
        Ok(())
    }
    fn write_function(&mut self, f: &MirFunction) -> Result<(), String> {
        self.write_callable_kind(f.capability);
        self.write_usize(f.parameter_capabilities.len())?;
        for &c in &f.parameter_capabilities {
            self.write_opt_callable_kind(c);
        }
        self.write_str(&f.name)?;
        self.write_bool(f.exported);
        self.write_usize(f.blocks.len())?;
        for block in &f.blocks {
            self.write_usize(block.instructions.len())?;
            for spanned in &block.instructions {
                self.write_instruction(&spanned.instruction)?;
                self.write_span(spanned.span)?;
            }
            match &block.terminator {
                None => self.write_bool(false),
                Some(t) => {
                    self.write_bool(true);
                    self.write_terminator(&t.terminator)?;
                    self.write_span(t.span)?;
                }
            }
        }
        self.write_usize(f.constants.len())?;
        for c in &f.constants {
            self.write_scalar(c)?;
        }
        self.write_usize(f.register_count)?;
        self.write_usize(f.register_types.len())?;
        for ty in &f.register_types {
            self.write_type(ty, 0)?;
        }
        self.write_usize(f.local_count)?;
        self.write_usize(f.local_mutability.len())?;
        for &m in &f.local_mutability {
            self.write_bool(m);
        }
        self.write_usize(f.local_types.len())?;
        for ty in &f.local_types {
            self.write_type(ty, 0)?;
        }
        self.write_usize(f.parameter_count)?;
        self.write_usize(f.parameter_types.len())?;
        for ty in &f.parameter_types {
            self.write_type(ty, 0)?;
        }
        self.write_type(&f.return_type, 0)?;
        self.write_usize(f.capture_count)?;
        self.write_usize(f.captured_locals.len())?;
        for &l in &f.captured_locals {
            self.write_usize(l)?;
        }
        self.write_span(f.span)
    }
    fn write_unit(&mut self, unit: &CachedMirUnit) -> Result<(), String> {
        self.write_function(&unit.mir_function)?;
        self.write_usize(unit.nested_closures.len())?;
        for (id, func) in &unit.nested_closures {
            self.write_usize(*id)?;
            self.write_function(func)?;
        }
        self.write_usize(unit.direct_call_demands.len())?;
        for (id, key, hash) in &unit.direct_call_demands {
            self.write_usize(*id)?;
            self.write_str(key)?;
            self.write_u128(*hash);
        }
        self.write_usize(unit.type_demands.len())?;
        for (id, name, hash) in &unit.type_demands {
            self.write_usize(*id)?;
            self.write_str(name)?;
            self.write_u128(*hash);
        }
        self.write_usize(unit.module_slot_demands.len())?;
        for (slot, key, hash) in &unit.module_slot_demands {
            self.write_usize(*slot)?;
            self.write_str(key)?;
            self.write_u128(*hash);
        }
        self.write_usize(unit.source_refs.len())?;
        for (src_id, name) in &unit.source_refs {
            self.write_u32(src_id.0);
            self.write_str(name)?;
        }
        self.write_usize(unit.generic_demands.len())?;
        for (old_id, tmpl_key, tmpl_hash, args) in &unit.generic_demands {
            self.write_usize(*old_id)?;
            self.write_str(tmpl_key)?;
            self.write_u128(*tmpl_hash);
            self.write_usize(args.len())?;
            for a in args {
                self.write_type(a, 0)?;
            }
        }
        self.write_usize(unit.native_demands.len())?;
        for (old_id, sym, sig) in &unit.native_demands {
            self.write_usize(*old_id)?;
            self.write_str(sym)?;
            self.write_type(sig, 0)?;
        }
        self.write_usize(unit.import_demands.len())?;
        for (old_id, name, declared, cap, sig) in &unit.import_demands {
            self.write_usize(*old_id)?;
            self.write_str(name)?;
            self.write_signature(declared)?;
            self.write_str(cap)?;
            self.write_type(sig, 0)?;
        }
        self.write_usize(unit.side_effects.concrete_types.len())?;
        for ty in &unit.side_effects.concrete_types {
            self.write_type(ty, 0)?;
        }
        self.write_usize(unit.side_effects.callbacks.len())?;
        for (a, b, tys) in &unit.side_effects.callbacks {
            self.write_str(a)?;
            self.write_str(b)?;
            self.write_usize(tys.len())?;
            for ty in tys {
                self.write_type(ty, 0)?;
            }
        }
        self.write_usize(unit.side_effects.trait_instances.len())?;
        for (target, req) in &unit.side_effects.trait_instances {
            self.write_type(target, 0)?;
            self.write_type(req, 0)?;
        }
        Ok(())
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "MIR cache offset overflow".to_owned())?;
        if end > self.bytes.len() {
            return Err("unexpected EOF in MIR cache".into());
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn read_bool(&mut self) -> Result<bool, String> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid bool in MIR cache".into()),
        }
    }
    fn read_u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn read_u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn read_u128(&mut self) -> Result<u128, String> {
        Ok(u128::from_le_bytes(self.take(16)?.try_into().unwrap()))
    }
    fn read_usize(&mut self) -> Result<usize, String> {
        Ok(self.read_u32()? as usize)
    }
    fn read_count(&mut self, max: usize) -> Result<usize, String> {
        let n = self.read_usize()?;
        if n > max || n > self.bytes.len().saturating_sub(self.pos) {
            return Err("collection count exceeds remaining MIR cache bytes".into());
        }
        Ok(n)
    }
    fn read_str(&mut self) -> Result<String, String> {
        let len = self.read_usize()?;
        if len > MAX_STRING_BYTES {
            return Err("string length exceeds limit".into());
        }
        let raw = self.take(len)?;
        std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| "invalid UTF-8 in MIR cache".to_owned())
    }
    fn read_span(&mut self) -> Result<Span, String> {
        let source = SourceId(self.read_u32()?);
        let start = self.read_usize()?;
        let end = self.read_usize()?;
        Ok(Span::in_source(source, start, end))
    }
    fn read_callable_kind(&mut self) -> Result<CallableKind, String> {
        match self.read_u8()? {
            1 => Ok(CallableKind::Once),
            2 => Ok(CallableKind::Mut),
            3 => Ok(CallableKind::Shared),
            _ => Err("invalid CallableKind tag".into()),
        }
    }
    fn read_opt_callable_kind(&mut self) -> Result<Option<CallableKind>, String> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(CallableKind::Once)),
            2 => Ok(Some(CallableKind::Mut)),
            3 => Ok(Some(CallableKind::Shared)),
            _ => Err("invalid Option<CallableKind> tag".into()),
        }
    }
    fn read_int_type(&mut self) -> Result<IntegerType, String> {
        match self.read_u8()? {
            0 => Ok(IntegerType::I8),
            1 => Ok(IntegerType::I16),
            2 => Ok(IntegerType::I32),
            3 => Ok(IntegerType::I64),
            4 => Ok(IntegerType::I128),
            5 => Ok(IntegerType::Isize),
            6 => Ok(IntegerType::U8),
            7 => Ok(IntegerType::U16),
            8 => Ok(IntegerType::U32),
            9 => Ok(IntegerType::U64),
            10 => Ok(IntegerType::U128),
            11 => Ok(IntegerType::Usize),
            _ => Err("invalid IntegerType tag".into()),
        }
    }
    fn read_float_type(&mut self) -> Result<FloatType, String> {
        match self.read_u8()? {
            0 => Ok(FloatType::F32),
            1 => Ok(FloatType::F64),
            _ => Err("invalid FloatType tag".into()),
        }
    }
    fn read_type(&mut self, depth: usize) -> Result<Type, String> {
        if depth > MAX_TYPE_DEPTH {
            return Err("type nesting depth exceeds limit".into());
        }
        Ok(match self.read_u8()? {
            0 => Type::Unit,
            1 => Type::Bool,
            2 => Type::Integer(self.read_int_type()?),
            3 => Type::Float(self.read_float_type()?),
            4 => Type::IntegerVariable(self.read_span()?),
            5 => Type::FloatVariable(self.read_span()?),
            6 => Type::IntegerInference(ExprId {
                source: SourceId(self.read_u32()?),
                local: self.read_u32()?,
            }),
            7 => Type::FloatInference(ExprId {
                source: SourceId(self.read_u32()?),
                local: self.read_u32()?,
            }),
            8 => Type::Char,
            9 => Type::String,
            10 => Type::Str,
            11 => {
                let n = self.read_count(MAX_COLLECTION)?;
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    items.push(self.read_type(depth + 1)?);
                }
                Type::Tuple(items)
            }
            12 => {
                let element = Box::new(self.read_type(depth + 1)?);
                let length = usize::try_from(self.read_u64()?)
                    .map_err(|_| "array length overflow".to_owned())?;
                Type::Array { element, length }
            }
            13 => {
                let element = Box::new(self.read_type(depth + 1)?);
                let length = self.read_str()?;
                Type::ArrayParameter { element, length }
            }
            14 => Type::ConstUsize(
                usize::try_from(self.read_u64()?).map_err(|_| "const usize overflow".to_owned())?,
            ),
            15 => Type::Slice(Box::new(self.read_type(depth + 1)?)),
            16 => Type::Reference {
                mutable: self.read_bool()?,
                inner: Box::new(self.read_type(depth + 1)?),
            },
            17 => {
                let parameters = if self.read_bool()? {
                    let n = self.read_count(MAX_COLLECTION)?;
                    let mut params = Vec::with_capacity(n);
                    for _ in 0..n {
                        params.push(self.read_type(depth + 1)?);
                    }
                    Some(params)
                } else {
                    None
                };
                let return_type = Box::new(self.read_type(depth + 1)?);
                Type::Function {
                    parameters,
                    return_type,
                }
            }
            18 => Type::Option(Box::new(self.read_type(depth + 1)?)),
            19 => Type::Result(
                Box::new(self.read_type(depth + 1)?),
                Box::new(self.read_type(depth + 1)?),
            ),
            20 => {
                let name = self.read_str()?;
                let n = self.read_count(MAX_COLLECTION)?;
                let mut arguments = Vec::with_capacity(n);
                for _ in 0..n {
                    arguments.push(self.read_type(depth + 1)?);
                }
                Type::Named { name, arguments }
            }
            21 => {
                let base = Box::new(self.read_type(depth + 1)?);
                let trait_name = if self.read_bool()? {
                    Some(self.read_str()?)
                } else {
                    None
                };
                let tn = self.read_count(MAX_COLLECTION)?;
                let mut trait_arguments = Vec::with_capacity(tn);
                for _ in 0..tn {
                    trait_arguments.push(self.read_type(depth + 1)?);
                }
                let name = self.read_str()?;
                let an = self.read_count(MAX_COLLECTION)?;
                let mut arguments = Vec::with_capacity(an);
                for _ in 0..an {
                    arguments.push(self.read_type(depth + 1)?);
                }
                Type::Associated {
                    base,
                    trait_name,
                    trait_arguments,
                    name,
                    arguments,
                }
            }
            22 => Type::Variable(self.read_str()?),
            23 => {
                let name = self.read_str()?;
                let n = self.read_count(MAX_COLLECTION)?;
                let mut bounds = Vec::with_capacity(n);
                for _ in 0..n {
                    bounds.push(self.read_type(depth + 1)?);
                }
                Type::BoundVariable { name, bounds }
            }
            24 => Type::Unknown,
            25 => {
                let name = self.read_str()?;
                let an = self.read_count(MAX_COLLECTION)?;
                let mut arguments = Vec::with_capacity(an);
                for _ in 0..an {
                    arguments.push(self.read_type(depth + 1)?);
                }
                let bn = self.read_count(MAX_COLLECTION)?;
                let mut bindings = Vec::with_capacity(bn);
                for _ in 0..bn {
                    let assoc = self.read_str()?;
                    let value = self.read_type(depth + 1)?;
                    bindings.push((assoc, value));
                }
                Type::ConstrainedTrait {
                    name,
                    arguments,
                    bindings,
                }
            }
            _ => return Err("invalid Type tag".into()),
        })
    }
    fn read_signature(&mut self) -> Result<FunctionSignature, String> {
        let parameters = if self.read_bool()? {
            let n = self.read_count(MAX_COLLECTION)?;
            let mut params = Vec::with_capacity(n);
            for _ in 0..n {
                params.push(self.read_type(0)?);
            }
            Some(params)
        } else {
            None
        };
        let return_type = self.read_type(0)?;
        Ok(FunctionSignature {
            parameters,
            return_type,
        })
    }
    fn read_scalar(&mut self) -> Result<Scalar, String> {
        Ok(match self.read_u8()? {
            0 => Scalar::Unit,
            1 => Scalar::Bool(self.read_bool()?),
            2 => Scalar::I8(self.read_u8()? as i8),
            3 => Scalar::I16(i16::from_le_bytes(self.take(2)?.try_into().unwrap())),
            4 => Scalar::I32(i32::from_le_bytes(self.take(4)?.try_into().unwrap())),
            5 => Scalar::I64(i64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            6 => Scalar::I128(i128::from_le_bytes(self.take(16)?.try_into().unwrap())),
            7 => Scalar::Isize(
                isize::try_from(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
                    .map_err(|_| "isize overflow".to_owned())?,
            ),
            8 => Scalar::U8(self.read_u8()?),
            9 => Scalar::U16(u16::from_le_bytes(self.take(2)?.try_into().unwrap())),
            10 => Scalar::U32(self.read_u32()?),
            11 => Scalar::U64(self.read_u64()?),
            12 => Scalar::U128(self.read_u128()?),
            13 => Scalar::Usize(
                usize::try_from(self.read_u64()?).map_err(|_| "usize overflow".to_owned())?,
            ),
            14 => Scalar::F32(f32::from_bits(self.read_u32()?)),
            15 => Scalar::F64(f64::from_bits(self.read_u64()?)),
            16 => Scalar::Char(
                char::from_u32(self.read_u32()?).ok_or_else(|| "invalid char".to_owned())?,
            ),
            17 => Scalar::String(self.read_str()?),
            _ => return Err("invalid Scalar tag".into()),
        })
    }
    fn read_unary_op(&mut self) -> Result<UnaryOp, String> {
        match self.read_u8()? {
            0 => Ok(UnaryOp::Negate),
            1 => Ok(UnaryOp::Not),
            2 => Ok(UnaryOp::Dereference),
            _ => Err("invalid UnaryOp tag".into()),
        }
    }
    fn read_binary_op(&mut self) -> Result<BinaryOp, String> {
        match self.read_u8()? {
            0 => Ok(BinaryOp::Add),
            1 => Ok(BinaryOp::Subtract),
            2 => Ok(BinaryOp::Multiply),
            3 => Ok(BinaryOp::Divide),
            4 => Ok(BinaryOp::Remainder),
            5 => Ok(BinaryOp::Equal),
            6 => Ok(BinaryOp::NotEqual),
            7 => Ok(BinaryOp::Greater),
            8 => Ok(BinaryOp::GreaterEqual),
            9 => Ok(BinaryOp::Less),
            10 => Ok(BinaryOp::LessEqual),
            11 => Ok(BinaryOp::BitAnd),
            12 => Ok(BinaryOp::BitOr),
            13 => Ok(BinaryOp::BitXor),
            14 => Ok(BinaryOp::ShiftLeft),
            15 => Ok(BinaryOp::ShiftRight),
            _ => Err("invalid BinaryOp tag".into()),
        }
    }
    fn read_usize_vec(&mut self) -> Result<Vec<usize>, String> {
        let n = self.read_count(MAX_COLLECTION)?;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(self.read_usize()?);
        }
        Ok(out)
    }
    fn read_place(&mut self) -> Result<MirPlace, String> {
        let local = self.read_usize()?;
        let n = self.read_count(MAX_COLLECTION)?;
        let mut projections = Vec::with_capacity(n);
        for _ in 0..n {
            projections.push(match self.read_u8()? {
                0 => MirProjection::Field(self.read_str()?),
                1 => MirProjection::RecordField {
                    type_id: self.read_usize()?,
                    index: self.read_usize()?,
                },
                2 => MirProjection::TupleField(self.read_usize()?),
                3 => MirProjection::Index(self.read_usize()?),
                4 => MirProjection::Deref,
                _ => return Err("invalid MirProjection tag".into()),
            });
        }
        Ok(MirPlace { local, projections })
    }
    fn read_instruction(&mut self) -> Result<MirInstruction, String> {
        Ok(match self.read_u8()? {
            0 => MirInstruction::LoadConstant {
                destination: self.read_usize()?,
                constant: self.read_usize()?,
            },
            1 => MirInstruction::LoadFunction {
                destination: self.read_usize()?,
                function: self.read_usize()?,
            },
            2 => MirInstruction::BindMethod {
                destination: self.read_usize()?,
                function: self.read_usize()?,
                receiver: self.read_usize()?,
            },
            3 => MirInstruction::BorrowTemporary {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                mutable: self.read_bool()?,
            },
            4 => MirInstruction::Reborrow {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                mutable: self.read_bool()?,
            },
            5 => MirInstruction::CoerceStr {
                destination: self.read_usize()?,
                source: self.read_usize()?,
            },
            6 => MirInstruction::CoerceSlice {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                mutable: self.read_bool()?,
            },
            7 => MirInstruction::CreateClosure {
                destination: self.read_usize()?,
                function: self.read_usize()?,
                captures: self.read_usize_vec()?,
            },
            8 => MirInstruction::TakeLocal {
                destination: self.read_usize()?,
                local: self.read_usize()?,
            },
            9 => MirInstruction::TakePlace {
                destination: self.read_usize()?,
                place: self.read_place()?,
            },
            10 => MirInstruction::StoreLocal {
                local: self.read_usize()?,
                source: self.read_usize()?,
            },
            11 => MirInstruction::BindModuleLocal {
                local: self.read_usize()?,
                slot: self.read_usize()?,
            },
            12 => MirInstruction::InitLocal {
                module_slot: if self.read_bool()? {
                    Some(self.read_usize()?)
                } else {
                    None
                },
                local: self.read_usize()?,
                source: self.read_usize()?,
            },
            13 => MirInstruction::DropLocal {
                local: self.read_usize()?,
            },
            14 => MirInstruction::DropRegister {
                register: self.read_usize()?,
            },
            15 => MirInstruction::BorrowLocal {
                destination: self.read_usize()?,
                local: self.read_usize()?,
                mutable: self.read_bool()?,
            },
            16 => MirInstruction::BorrowPlace {
                destination: self.read_usize()?,
                place: self.read_place()?,
                mutable: self.read_bool()?,
            },
            17 => MirInstruction::Dereference {
                destination: self.read_usize()?,
                source: self.read_usize()?,
            },
            18 => MirInstruction::FollowReference {
                destination: self.read_usize()?,
                source: self.read_usize()?,
            },
            19 => MirInstruction::StoreDereference {
                reference: self.read_usize()?,
                source: self.read_usize()?,
            },
            20 => MirInstruction::StorePlace {
                place: self.read_place()?,
                source: self.read_usize()?,
            },
            21 => MirInstruction::IntoIterator {
                destination: self.read_usize()?,
                source: self.read_usize()?,
            },
            22 => MirInstruction::Unary {
                destination: self.read_usize()?,
                operator: self.read_unary_op()?,
                operand: self.read_usize()?,
            },
            23 => MirInstruction::NumericUnary {
                destination: self.read_usize()?,
                operator: self.read_unary_op()?,
                operand: self.read_usize()?,
                kind: match self.read_u8()? {
                    0 => NumericUnaryKind::Integer(self.read_int_type()?),
                    1 => NumericUnaryKind::Float(self.read_float_type()?),
                    2 => NumericUnaryKind::Bool,
                    _ => return Err("invalid NumericUnaryKind tag".into()),
                },
            },
            24 => MirInstruction::Cast {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                from: self.read_int_type()?,
                target: self.read_int_type()?,
            },
            25 => MirInstruction::Binary {
                destination: self.read_usize()?,
                left: self.read_usize()?,
                operator: self.read_binary_op()?,
                right: self.read_usize()?,
            },
            26 => MirInstruction::IntegerBinary {
                destination: self.read_usize()?,
                left: self.read_usize()?,
                operator: self.read_binary_op()?,
                right: self.read_usize()?,
                integer: self.read_int_type()?,
            },
            27 => MirInstruction::FloatBinary {
                destination: self.read_usize()?,
                left: self.read_usize()?,
                operator: self.read_binary_op()?,
                right: self.read_usize()?,
                float: self.read_float_type()?,
            },
            28 => MirInstruction::Call {
                destination: self.read_usize()?,
                function: self.read_usize()?,
                arguments: self.read_usize_vec()?,
            },
            29 => MirInstruction::CallValue {
                destination: self.read_usize()?,
                callee: self.read_usize()?,
                arguments: self.read_usize_vec()?,
            },
            30 => MirInstruction::CallImport {
                destination: self.read_usize()?,
                name: self.read_str()?,
                signature: self.read_signature()?,
                capability: self.read_str()?,
                arguments: self.read_usize_vec()?,
            },
            31 => {
                let destination = self.read_usize()?;
                let symbol = self.read_str()?;
                let pn = self.read_count(MAX_COLLECTION)?;
                let mut parameter_types = Vec::with_capacity(pn);
                for _ in 0..pn {
                    parameter_types.push(self.read_type(0)?);
                }
                let return_type = self.read_type(0)?;
                let arguments = self.read_usize_vec()?;
                MirInstruction::CallNative {
                    destination,
                    symbol,
                    parameter_types,
                    return_type,
                    arguments,
                }
            }
            32 => {
                let destination = self.read_usize()?;
                let type_id = self.read_usize()?;
                let expected = self.read_type(0)?;
                let variant = if self.read_bool()? {
                    Some(self.read_str()?)
                } else {
                    None
                };
                let fn_count = self.read_count(MAX_COLLECTION)?;
                let mut fields = Vec::with_capacity(fn_count);
                for _ in 0..fn_count {
                    fields.push((self.read_str()?, self.read_usize()?));
                }
                MirInstruction::ConstructRecord {
                    destination,
                    type_id,
                    expected,
                    variant,
                    fields,
                }
            }
            33 => MirInstruction::ConstructTupleVariant {
                destination: self.read_usize()?,
                type_id: self.read_usize()?,
                expected: self.read_type(0)?,
                variant: self.read_str()?,
                fields: self.read_usize_vec()?,
            },
            34 => MirInstruction::ConstructUnitVariant {
                destination: self.read_usize()?,
                type_id: self.read_usize()?,
                expected: self.read_type(0)?,
                variant: self.read_str()?,
            },
            35 => MirInstruction::BuildTuple {
                expected: self.read_type(0)?,
                destination: self.read_usize()?,
                elements: self.read_usize_vec()?,
            },
            36 => MirInstruction::BuildArray {
                expected: self.read_type(0)?,
                destination: self.read_usize()?,
                elements: self.read_usize_vec()?,
            },
            37 => MirInstruction::BuildRepeatArray {
                expected: self.read_type(0)?,
                destination: self.read_usize()?,
                value: self.read_usize()?,
                count: self.read_usize()?,
            },
            38 => MirInstruction::BuildRange {
                destination: self.read_usize()?,
                start: self.read_usize()?,
                end: self.read_usize()?,
            },
            39 => MirInstruction::BuildOptionNone {
                destination: self.read_usize()?,
                item_type: self.read_type(0)?,
            },
            40 => MirInstruction::BuildOptionSome {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                item_type: self.read_type(0)?,
            },
            41 => MirInstruction::BuildResultOk {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                result_type: self.read_type(0)?,
            },
            42 => MirInstruction::BuildResultErr {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                result_type: self.read_type(0)?,
            },
            43 => MirInstruction::TryResult {
                destination: self.read_usize()?,
                source: self.read_usize()?,
            },
            44 => MirInstruction::ReadTag {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                type_id: self.read_usize()?,
            },
            45 => MirInstruction::ProjectField {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                type_id: self.read_usize()?,
                variant: if self.read_bool()? {
                    Some(self.read_usize()?)
                } else {
                    None
                },
                field: self.read_usize()?,
                access: match self.read_u8()? {
                    0 => FieldAccess::BorrowShared,
                    1 => FieldAccess::BorrowMut,
                    2 => FieldAccess::Move,
                    _ => return Err("invalid FieldAccess tag".into()),
                },
            },
            46 => MirInstruction::ProjectElement {
                destination: self.read_usize()?,
                source: self.read_usize()?,
                index: self.read_usize()?,
                access: match self.read_u8()? {
                    0 => FieldAccess::BorrowShared,
                    1 => FieldAccess::BorrowMut,
                    2 => FieldAccess::Move,
                    _ => return Err("invalid FieldAccess tag".into()),
                },
            },
            _ => return Err("invalid MirInstruction tag".into()),
        })
    }
    fn read_terminator(&mut self) -> Result<MirTerminator, String> {
        Ok(match self.read_u8()? {
            0 => MirTerminator::Goto(self.read_usize()?),
            1 => MirTerminator::Branch {
                condition: self.read_usize()?,
                then_block: self.read_usize()?,
                else_block: self.read_usize()?,
            },
            2 => {
                let tag = self.read_usize()?;
                let n = self.read_count(MAX_COLLECTION)?;
                let mut targets = Vec::with_capacity(n);
                for _ in 0..n {
                    targets.push((self.read_u32()?, self.read_usize()?));
                }
                let default = self.read_usize()?;
                MirTerminator::SwitchTag {
                    tag,
                    targets,
                    default,
                }
            }
            3 => MirTerminator::IteratorNext {
                iterator: self.read_usize()?,
                destination: self.read_usize()?,
                some_block: self.read_usize()?,
                none_block: self.read_usize()?,
            },
            4 => MirTerminator::MatchFail,
            5 => MirTerminator::Return(self.read_usize()?),
            _ => return Err("invalid MirTerminator tag".into()),
        })
    }
    fn read_function(&mut self) -> Result<MirFunction, String> {
        let capability = self.read_callable_kind()?;
        let cap_n = self.read_count(MAX_COLLECTION)?;
        let mut parameter_capabilities = Vec::with_capacity(cap_n);
        for _ in 0..cap_n {
            parameter_capabilities.push(self.read_opt_callable_kind()?);
        }
        let name = self.read_str()?;
        let exported = self.read_bool()?;
        let bn = self.read_count(MAX_COLLECTION)?;
        let mut blocks = Vec::with_capacity(bn);
        for _ in 0..bn {
            let in_n = self.read_count(MAX_COLLECTION)?;
            let mut instructions = Vec::with_capacity(in_n);
            for _ in 0..in_n {
                let instruction = self.read_instruction()?;
                let span = self.read_span()?;
                instructions.push(SpannedInstruction { instruction, span });
            }
            let terminator = if self.read_bool()? {
                let terminator = self.read_terminator()?;
                let span = self.read_span()?;
                Some(SpannedTerminator { terminator, span })
            } else {
                None
            };
            blocks.push(BasicBlock {
                instructions,
                terminator,
            });
        }
        let cn = self.read_count(MAX_COLLECTION)?;
        let mut constants = Vec::with_capacity(cn);
        for _ in 0..cn {
            constants.push(self.read_scalar()?);
        }
        let register_count = self.read_usize()?;
        let rtn = self.read_count(MAX_COLLECTION)?;
        let mut register_types = Vec::with_capacity(rtn);
        for _ in 0..rtn {
            register_types.push(self.read_type(0)?);
        }
        let local_count = self.read_usize()?;
        let lmn = self.read_count(MAX_COLLECTION)?;
        let mut local_mutability = Vec::with_capacity(lmn);
        for _ in 0..lmn {
            local_mutability.push(self.read_bool()?);
        }
        let ltn = self.read_count(MAX_COLLECTION)?;
        let mut local_types = Vec::with_capacity(ltn);
        for _ in 0..ltn {
            local_types.push(self.read_type(0)?);
        }
        let parameter_count = self.read_usize()?;
        let ptn = self.read_count(MAX_COLLECTION)?;
        let mut parameter_types = Vec::with_capacity(ptn);
        for _ in 0..ptn {
            parameter_types.push(self.read_type(0)?);
        }
        let return_type = self.read_type(0)?;
        let capture_count = self.read_usize()?;
        let captured_locals = self.read_usize_vec()?;
        let span = self.read_span()?;
        Ok(MirFunction {
            capability,
            parameter_capabilities,
            name,
            exported,
            blocks,
            constants,
            register_count,
            register_types,
            local_count,
            local_mutability,
            local_types,
            parameter_count,
            parameter_types,
            return_type,
            capture_count,
            captured_locals,
            span,
        })
    }
    fn read_unit(&mut self) -> Result<CachedMirUnit, String> {
        let mir_function = self.read_function()?;
        let ncn = self.read_count(MAX_COLLECTION)?;
        let mut nested_closures = Vec::with_capacity(ncn);
        for _ in 0..ncn {
            nested_closures.push((self.read_usize()?, self.read_function()?));
        }
        let dcn = self.read_count(MAX_COLLECTION)?;
        let mut direct_call_demands = Vec::with_capacity(dcn);
        for _ in 0..dcn {
            direct_call_demands.push((self.read_usize()?, self.read_str()?, self.read_u128()?));
        }
        let trn = self.read_count(MAX_COLLECTION)?;
        let mut type_demands: Vec<(TypeId, String, u128)> = Vec::with_capacity(trn);
        for _ in 0..trn {
            type_demands.push((self.read_usize()?, self.read_str()?, self.read_u128()?));
        }
        let msn = self.read_count(MAX_COLLECTION)?;
        let mut module_slot_demands = Vec::with_capacity(msn);
        for _ in 0..msn {
            module_slot_demands.push((self.read_usize()?, self.read_str()?, self.read_u128()?));
        }
        let srn = self.read_count(MAX_COLLECTION)?;
        let mut source_refs = Vec::with_capacity(srn);
        for _ in 0..srn {
            source_refs.push((SourceId(self.read_u32()?), self.read_str()?));
        }
        let gdn = self.read_count(MAX_COLLECTION)?;
        let mut generic_demands: Vec<(FunctionId, String, u128, Vec<Type>)> =
            Vec::with_capacity(gdn);
        for _ in 0..gdn {
            let old_id = self.read_usize()?;
            let key = self.read_str()?;
            let hash = self.read_u128()?;
            let an = self.read_count(MAX_COLLECTION)?;
            let mut args = Vec::with_capacity(an);
            for _ in 0..an {
                args.push(self.read_type(0)?);
            }
            generic_demands.push((old_id, key, hash, args));
        }
        let ndn = self.read_count(MAX_COLLECTION)?;
        let mut native_demands = Vec::with_capacity(ndn);
        for _ in 0..ndn {
            native_demands.push((self.read_usize()?, self.read_str()?, self.read_type(0)?));
        }
        let idn = self.read_count(MAX_COLLECTION)?;
        let mut import_demands = Vec::with_capacity(idn);
        for _ in 0..idn {
            import_demands.push((
                self.read_usize()?,
                self.read_str()?,
                self.read_signature()?,
                self.read_str()?,
                self.read_type(0)?,
            ));
        }
        let ctn = self.read_count(MAX_COLLECTION)?;
        let mut concrete_types = Vec::with_capacity(ctn);
        for _ in 0..ctn {
            concrete_types.push(self.read_type(0)?);
        }
        let cbn = self.read_count(MAX_COLLECTION)?;
        let mut callbacks = Vec::with_capacity(cbn);
        for _ in 0..cbn {
            let a = self.read_str()?;
            let b = self.read_str()?;
            let tn = self.read_count(MAX_COLLECTION)?;
            let mut tys = Vec::with_capacity(tn);
            for _ in 0..tn {
                tys.push(self.read_type(0)?);
            }
            callbacks.push((a, b, tys));
        }
        let tin = self.read_count(MAX_COLLECTION)?;
        let mut trait_instances = Vec::with_capacity(tin);
        for _ in 0..tin {
            trait_instances.push((self.read_type(0)?, self.read_type(0)?));
        }
        Ok(CachedMirUnit {
            mir_function,
            nested_closures,
            direct_call_demands,
            type_demands,
            module_slot_demands,
            source_refs,
            generic_demands,
            native_demands,
            import_demands,
            side_effects: FunctionSideEffects {
                concrete_types,
                callbacks,
                trait_instances,
            },
        })
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}
