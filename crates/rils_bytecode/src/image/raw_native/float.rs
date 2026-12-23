//! Tier 1 zero-boxing raw stubs for built-in floating-point (`f32`/`f64`) intrinsics.

use std::ptr;

use crate::{
    image::{BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind, vm_op::SlotRef},
    types::{FloatType, IntegerType},
};

#[derive(Clone, Copy)]
pub(in crate::image) enum FloatPlan {
    Pred {
        kind: FloatType,
        op: FloatPredOp,
        self_is_ref: bool,
        fallback_import: u32,
    },
    Unary {
        kind: FloatType,
        op: FloatUnaryOp,
        self_is_ref: bool,
        fallback_import: u32,
    },
    Binary {
        kind: FloatType,
        op: FloatBinaryOp,
        self_is_ref: bool,
        fallback_import: u32,
    },
    Powi {
        kind: FloatType,
        self_is_ref: bool,
        fallback_import: u32,
    },
    Ternary {
        kind: FloatType,
        op: FloatTernaryOp,
        self_is_ref: bool,
        fallback_import: u32,
    },
    Convert {
        src_kind: FloatType,
        dst_kind: FloatType,
        self_is_ref: bool,
        fallback_import: u32,
    },
    ToBits {
        kind: FloatType,
        self_is_ref: bool,
        fallback_import: u32,
    },
    FromBits {
        kind: FloatType,
    },
    FloatParse {
        kind: FloatType,
        payload_offset: u32,
    },
}

#[derive(Clone, Copy)]
pub(in crate::image) enum FloatUnaryOp {
    Abs,
    Signum,
    Floor,
    Ceil,
    Round,
    Trunc,
    Fract,
    Sqrt,
    Recip,
    Ln,
    Log2,
    Log10,
    Exp,
    Exp2,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum FloatPredOp {
    Nan,
    Infinite,
    Finite,
    Normal,
    SignPositive,
    SignNegative,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum FloatBinaryOp {
    Copysign,
    Min,
    Max,
    Powf,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum FloatTernaryOp {
    Clamp,
    MulAdd,
}

fn unwrap_float_arg(slot: SlotRef, layouts: &LayoutTable) -> Option<(FloatType, bool)> {
    match layouts.get(slot.layout_id).kind {
        VmLayoutKind::Float(kind) => Some((kind, false)),
        VmLayoutKind::VmRef { inner, .. } => match layouts.get(inner).kind {
            VmLayoutKind::Float(kind) => Some((kind, true)),
            _ => None,
        },
        _ => None,
    }
}

pub(in crate::image) fn link_float(
    name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<FloatPlan> {
    let (kind, self_is_ref) = unwrap_float_arg(*args.first()?, layouts)?;
    if args.len() == 1 {
        if let Some(op) = match name {
            "is_nan" => Some(FloatPredOp::Nan),
            "is_infinite" => Some(FloatPredOp::Infinite),
            "is_finite" => Some(FloatPredOp::Finite),
            "is_normal" => Some(FloatPredOp::Normal),
            "is_sign_positive" => Some(FloatPredOp::SignPositive),
            "is_sign_negative" => Some(FloatPredOp::SignNegative),
            _ => None,
        } && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool)
        {
            return Some(FloatPlan::Pred {
                kind,
                op,
                self_is_ref,
                fallback_import,
            });
        }
        if let Some(op) = match name {
            "abs" => Some(FloatUnaryOp::Abs),
            "signum" => Some(FloatUnaryOp::Signum),
            "floor" => Some(FloatUnaryOp::Floor),
            "ceil" => Some(FloatUnaryOp::Ceil),
            "round" => Some(FloatUnaryOp::Round),
            "trunc" => Some(FloatUnaryOp::Trunc),
            "fract" => Some(FloatUnaryOp::Fract),
            "sqrt" => Some(FloatUnaryOp::Sqrt),
            "recip" => Some(FloatUnaryOp::Recip),
            "ln" => Some(FloatUnaryOp::Ln),
            "log2" => Some(FloatUnaryOp::Log2),
            "log10" => Some(FloatUnaryOp::Log10),
            "exp" => Some(FloatUnaryOp::Exp),
            "exp2" => Some(FloatUnaryOp::Exp2),
            _ => None,
        } && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Float(k) if k == kind)
        {
            return Some(FloatPlan::Unary {
                kind,
                op,
                self_is_ref,
                fallback_import,
            });
        }
        if let Some(dst_kind) = match name {
            "to_f32" => Some(FloatType::F32),
            "to_f64" => Some(FloatType::F64),
            _ => None,
        } && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Float(k) if k == dst_kind)
        {
            return Some(FloatPlan::Convert {
                src_kind: kind,
                dst_kind,
                self_is_ref,
                fallback_import,
            });
        }
    } else if args.len() == 2
        && matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Float(k) if k == kind)
        && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Float(k) if k == kind)
    {
        if let Some(op) = match name {
            "copysign" => Some(FloatBinaryOp::Copysign),
            "min" => Some(FloatBinaryOp::Min),
            "max" => Some(FloatBinaryOp::Max),
            "powf" => Some(FloatBinaryOp::Powf),
            _ => None,
        } {
            return Some(FloatPlan::Binary {
                kind,
                op,
                self_is_ref,
                fallback_import,
            });
        }
    } else if args.len() == 2
        && name == "powi"
        && matches!(
            layouts.get(args[1].layout_id).kind,
            VmLayoutKind::Integer(IntegerType::I32)
        )
        && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Float(k) if k == kind)
    {
        return Some(FloatPlan::Powi {
            kind,
            self_is_ref,
            fallback_import,
        });
    } else if args.len() == 3
        && matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Float(k) if k == kind)
        && matches!(layouts.get(args[2].layout_id).kind, VmLayoutKind::Float(k) if k == kind)
        && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Float(k) if k == kind)
        && let Some(op) = match name {
            "clamp" => Some(FloatTernaryOp::Clamp),
            "mul_add" => Some(FloatTernaryOp::MulAdd),
            _ => None,
        }
    {
        return Some(FloatPlan::Ternary {
            kind,
            op,
            self_is_ref,
            fallback_import,
        });
    }
    None
}

pub(in crate::image) fn link_float_member(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<FloatPlan> {
    let kind = match owner_name {
        "f32" => FloatType::F32,
        "f64" => FloatType::F64,
        _ => return None,
    };
    let bits_int = match kind {
        FloatType::F32 => IntegerType::U32,
        FloatType::F64 => IntegerType::U64,
    };
    match member_name {
        "to_bits" if args.len() == 1 => {
            let (arg_kind, self_is_ref) = unwrap_float_arg(args[0], layouts)?;
            if arg_kind == kind
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Integer(k) if k == bits_int)
            {
                return Some(FloatPlan::ToBits {
                    kind,
                    self_is_ref,
                    fallback_import,
                });
            }
        }
        "from_bits"
            if args.len() == 1
                && matches!(layouts.get(args[0].layout_id).kind, VmLayoutKind::Integer(k) if k == bits_int)
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Float(k) if k == kind) =>
        {
            return Some(FloatPlan::FromBits { kind });
        }
        "from_str"
            if args.len() == 1
                && matches!(layouts.get(args[0].layout_id).kind, VmLayoutKind::StrRef) =>
        {
            if let VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } = layouts.get(dst.layout_id).kind
                && matches!(layouts.get(ok).kind, VmLayoutKind::Float(k) if k == kind)
            {
                let err_layout = layouts.get(err);
                let err_ok = matches!(
                    &err_layout.kind,
                    VmLayoutKind::Variant { name, variants, .. }
                        if (name == "ParseFloatError" || name == "core::num::ParseFloatError")
                            && variants.len() == 2
                ) && err_layout.size == 4
                    && err_layout.is_bitwise_copy();
                if err_ok {
                    return Some(FloatPlan::FloatParse {
                        kind,
                        payload_offset,
                    });
                }
            }
        }
        _ => {}
    }
    None
}

#[inline]
fn resolve_self_ptr(
    vm: &VirtualMachine<'_>,
    base: *mut u8,
    arg0: SlotRef,
    self_is_ref: bool,
) -> Option<*const u8> {
    if !self_is_ref {
        Some(unsafe { base.add(arg0.byte_offset as usize) })
    } else {
        vm.deref_direct_ref(base, arg0)
            .map(|(_, ptr)| ptr as *const u8)
    }
}

macro_rules! run_float_pred {
    ($t:ty, $a_ptr:expr, $op:expr) => {{
        let a = unsafe { ptr::read($a_ptr.cast::<$t>()) };
        match $op {
            FloatPredOp::Nan => a.is_nan(),
            FloatPredOp::Infinite => a.is_infinite(),
            FloatPredOp::Finite => a.is_finite(),
            FloatPredOp::Normal => a.is_normal(),
            FloatPredOp::SignPositive => a.is_sign_positive(),
            FloatPredOp::SignNegative => a.is_sign_negative(),
        }
    }};
}

macro_rules! run_float_unary {
    ($t:ty, $a_ptr:expr, $dst:expr, $op:expr) => {{
        let a = unsafe { ptr::read($a_ptr.cast::<$t>()) };
        let r = match $op {
            FloatUnaryOp::Abs => a.abs(),
            FloatUnaryOp::Signum => a.signum(),
            FloatUnaryOp::Floor => a.floor(),
            FloatUnaryOp::Ceil => a.ceil(),
            FloatUnaryOp::Round => a.round(),
            FloatUnaryOp::Trunc => a.trunc(),
            FloatUnaryOp::Fract => a.fract(),
            FloatUnaryOp::Sqrt => a.sqrt(),
            FloatUnaryOp::Recip => a.recip(),
            FloatUnaryOp::Ln => a.ln(),
            FloatUnaryOp::Log2 => a.log2(),
            FloatUnaryOp::Log10 => a.log10(),
            FloatUnaryOp::Exp => a.exp(),
            FloatUnaryOp::Exp2 => a.exp2(),
        };
        unsafe { ptr::write($dst.cast::<$t>(), r) };
    }};
}

macro_rules! run_float_binary {
    ($t:ty, $a_ptr:expr, $b_ptr:expr, $dst:expr, $op:expr) => {{
        let a = unsafe { ptr::read($a_ptr.cast::<$t>()) };
        let b = unsafe { ptr::read($b_ptr.cast::<$t>()) };
        let r = match $op {
            FloatBinaryOp::Copysign => a.copysign(b),
            FloatBinaryOp::Min => a.min(b),
            FloatBinaryOp::Max => a.max(b),
            FloatBinaryOp::Powf => a.powf(b),
        };
        unsafe { ptr::write($dst.cast::<$t>(), r) };
    }};
}

impl VirtualMachine<'_> {
    pub(in crate::image) fn exec_float_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: FloatPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            FloatPlan::Pred {
                kind,
                op,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let r = match kind {
                    FloatType::F32 => run_float_pred!(f32, a_ptr, op),
                    FloatType::F64 => run_float_pred!(f64, a_ptr, op),
                };
                unsafe { ptr::write(dst_ptr.cast::<bool>(), r) };
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            FloatPlan::Unary {
                kind,
                op,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                match kind {
                    FloatType::F32 => run_float_unary!(f32, a_ptr, dst_ptr, op),
                    FloatType::F64 => run_float_unary!(f64, a_ptr, dst_ptr, op),
                }
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            FloatPlan::Binary {
                kind,
                op,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let b_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                match kind {
                    FloatType::F32 => run_float_binary!(f32, a_ptr, b_ptr, dst_ptr, op),
                    FloatType::F64 => run_float_binary!(f64, a_ptr, b_ptr, dst_ptr, op),
                }
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            FloatPlan::Powi {
                kind,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let exp =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<i32>()) };
                match kind {
                    FloatType::F32 => {
                        let a = unsafe { ptr::read(a_ptr.cast::<f32>()) };
                        unsafe { ptr::write(dst_ptr.cast::<f32>(), a.powi(exp)) };
                    }
                    FloatType::F64 => {
                        let a = unsafe { ptr::read(a_ptr.cast::<f64>()) };
                        unsafe { ptr::write(dst_ptr.cast::<f64>(), a.powi(exp)) };
                    }
                }
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            FloatPlan::Ternary {
                kind,
                op,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let b_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                let c_ptr = unsafe { base.add(args[2].byte_offset as usize) };
                macro_rules! run_ternary {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let b = unsafe { ptr::read(b_ptr.cast::<$t>()) };
                        let c = unsafe { ptr::read(c_ptr.cast::<$t>()) };
                        let r = match op {
                            FloatTernaryOp::Clamp => {
                                if b.is_nan() || c.is_nan() || b > c {
                                    if self_is_ref {
                                        self.exec_drop_register(base, args[0]);
                                    }
                                    return Err(BytecodeError::new(
                                        "float clamp requires non-NaN bounds with min <= max",
                                        span,
                                    ));
                                }
                                a.clamp(b, c)
                            }
                            FloatTernaryOp::MulAdd => a.mul_add(b, c),
                        };
                        unsafe { ptr::write(dst_ptr.cast::<$t>(), r) };
                    }};
                }
                match kind {
                    FloatType::F32 => run_ternary!(f32),
                    FloatType::F64 => run_ternary!(f64),
                }
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            FloatPlan::Convert {
                src_kind,
                dst_kind,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                match (src_kind, dst_kind) {
                    (FloatType::F32, FloatType::F32) => {
                        let v = unsafe { ptr::read(a_ptr.cast::<f32>()) };
                        unsafe { ptr::write(dst_ptr.cast::<f32>(), v) };
                    }
                    (FloatType::F32, FloatType::F64) => {
                        let v = unsafe { ptr::read(a_ptr.cast::<f32>()) };
                        unsafe { ptr::write(dst_ptr.cast::<f64>(), f64::from(v)) };
                    }
                    (FloatType::F64, FloatType::F32) => {
                        let v = unsafe { ptr::read(a_ptr.cast::<f64>()) };
                        unsafe { ptr::write(dst_ptr.cast::<f32>(), v as f32) };
                    }
                    (FloatType::F64, FloatType::F64) => {
                        let v = unsafe { ptr::read(a_ptr.cast::<f64>()) };
                        unsafe { ptr::write(dst_ptr.cast::<f64>(), v) };
                    }
                }
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            FloatPlan::ToBits {
                kind,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                match kind {
                    FloatType::F32 => {
                        let v = unsafe { ptr::read(a_ptr.cast::<f32>()) };
                        unsafe { ptr::write(dst_ptr.cast::<u32>(), v.to_bits()) };
                    }
                    FloatType::F64 => {
                        let v = unsafe { ptr::read(a_ptr.cast::<f64>()) };
                        unsafe { ptr::write(dst_ptr.cast::<u64>(), v.to_bits()) };
                    }
                }
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            FloatPlan::FromBits { kind } => {
                let a_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                match kind {
                    FloatType::F32 => {
                        let bits = unsafe { ptr::read(a_ptr.cast::<u32>()) };
                        unsafe { ptr::write(dst_ptr.cast::<f32>(), f32::from_bits(bits)) };
                    }
                    FloatType::F64 => {
                        let bits = unsafe { ptr::read(a_ptr.cast::<u64>()) };
                        unsafe { ptr::write(dst_ptr.cast::<f64>(), f64::from_bits(bits)) };
                    }
                }
            }
            FloatPlan::FloatParse {
                kind,
                payload_offset,
            } => {
                let s_ref = unsafe {
                    *base
                        .add(args[0].byte_offset as usize)
                        .cast::<crate::image::borrow::VmStrRef>()
                };
                let text = unsafe { s_ref.as_str() };
                match kind {
                    FloatType::F32 => match rils_stdlib::stdlib::num::parse_float::<f32>(text) {
                        Ok(v) => unsafe {
                            ptr::write(dst_ptr.cast::<u32>(), 0u32);
                            ptr::write(dst_ptr.add(payload_offset as usize).cast::<f32>(), v);
                        },
                        Err(err) => {
                            let tag = match err {
                                rils_stdlib::stdlib::num::ParseFloatError::Empty => 0u32,
                                rils_stdlib::stdlib::num::ParseFloatError::Invalid => 1u32,
                            };
                            unsafe {
                                ptr::write(dst_ptr.cast::<u32>(), 1u32);
                                ptr::write(dst_ptr.add(payload_offset as usize).cast::<u32>(), tag);
                            }
                        }
                    },
                    FloatType::F64 => match rils_stdlib::stdlib::num::parse_float::<f64>(text) {
                        Ok(v) => unsafe {
                            ptr::write(dst_ptr.cast::<u32>(), 0u32);
                            ptr::write(dst_ptr.add(payload_offset as usize).cast::<f64>(), v);
                        },
                        Err(err) => {
                            let tag = match err {
                                rils_stdlib::stdlib::num::ParseFloatError::Empty => 0u32,
                                rils_stdlib::stdlib::num::ParseFloatError::Invalid => 1u32,
                            };
                            unsafe {
                                ptr::write(dst_ptr.cast::<u32>(), 1u32);
                                ptr::write(dst_ptr.add(payload_offset as usize).cast::<u32>(), tag);
                            }
                        }
                    },
                }
                self.exec_drop_register(base, args[0]);
                unsafe { self.mark_slot_init(base, dst) };
            }
        }
        Ok(())
    }
}
