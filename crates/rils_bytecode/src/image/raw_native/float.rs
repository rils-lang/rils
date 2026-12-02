//! Tier 1 zero-boxing raw stubs for built-in floating-point (`f32`/`f64`) intrinsics.

use std::ptr;

use crate::{
    image::{BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind, vm_op::SlotRef},
    types::FloatType,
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
    Ternary {
        kind: FloatType,
        op: FloatTernaryOp,
        self_is_ref: bool,
        fallback_import: u32,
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
    } else if args.len() == 2
        && matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Float(k) if k == kind)
        && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Float(k) if k == kind)
    {
        if let Some(op) = match name {
            "copysign" => Some(FloatBinaryOp::Copysign),
            "min" => Some(FloatBinaryOp::Min),
            "max" => Some(FloatBinaryOp::Max),
            _ => None,
        } {
            return Some(FloatPlan::Binary {
                kind,
                op,
                self_is_ref,
                fallback_import,
            });
        }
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
        }
        Ok(())
    }
}
