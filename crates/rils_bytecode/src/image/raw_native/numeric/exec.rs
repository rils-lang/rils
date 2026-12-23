//! Execution of Tier 1 integer and primitive raw native plans.

use std::ptr;

use rils_stdlib::stdlib::num::{
    FloatToInt, TryFromFloatError, TryFromIntError, try_from_signed, try_from_unsigned,
};

use crate::{
    image::{BytecodeError, Span, VirtualMachine, vm_op::SlotRef},
    types::IntegerType,
};

use super::{
    IntBinaryOp, IntBitCountOp, IntCheckedBinaryOp, IntCheckedU32Op, IntCheckedUnaryOp,
    IntOverflowBinaryOp, IntOverflowU32Op, IntOverflowUnaryOp, IntU32Op, IntUnaryOp, NumericPlan,
};

trait IntMag: Copy {
    fn checked_abs_m(self) -> Option<Self>;
    fn saturating_abs_m(self) -> Self;
    fn overflowing_abs_m(self) -> (Self, bool);
    fn saturating_neg_m(self) -> Self;
}

macro_rules! impl_signed_mag {
    ($($t:ty),*) => {$(
        impl IntMag for $t {
            #[inline] fn checked_abs_m(self) -> Option<Self> { self.checked_abs() }
            #[inline] fn saturating_abs_m(self) -> Self { self.saturating_abs() }
            #[inline] fn overflowing_abs_m(self) -> (Self, bool) { self.overflowing_abs() }
            #[inline] fn saturating_neg_m(self) -> Self { self.saturating_neg() }
        }
    )*};
}

macro_rules! impl_unsigned_mag {
    ($($t:ty),*) => {$(
        impl IntMag for $t {
            #[inline] fn checked_abs_m(self) -> Option<Self> { Some(self) }
            #[inline] fn saturating_abs_m(self) -> Self { self }
            #[inline] fn overflowing_abs_m(self) -> (Self, bool) { (self, false) }
            #[inline] fn saturating_neg_m(self) -> Self { 0 }
        }
    )*};
}

impl_signed_mag!(i8, i16, i32, i64, i128, isize);
impl_unsigned_mag!(u8, u16, u32, u64, u128, usize);

macro_rules! dispatch_int {
    ($kind:expr, $mac:ident $(, $rest:expr)*) => {
        match $kind {
            IntegerType::I8 => $mac!(i8 $(, $rest)*),
            IntegerType::I16 => $mac!(i16 $(, $rest)*),
            IntegerType::I32 => $mac!(i32 $(, $rest)*),
            IntegerType::I64 => $mac!(i64 $(, $rest)*),
            IntegerType::I128 => $mac!(i128 $(, $rest)*),
            IntegerType::Isize => $mac!(isize $(, $rest)*),
            IntegerType::U8 => $mac!(u8 $(, $rest)*),
            IntegerType::U16 => $mac!(u16 $(, $rest)*),
            IntegerType::U32 => $mac!(u32 $(, $rest)*),
            IntegerType::U64 => $mac!(u64 $(, $rest)*),
            IntegerType::U128 => $mac!(u128 $(, $rest)*),
            IntegerType::Usize => $mac!(usize $(, $rest)*),
        }
    };
}

#[inline]
unsafe fn write_opt_int<T>(dst: *mut u8, item_offset: u32, val: Option<T>) {
    match val {
        Some(v) => unsafe {
            *dst = 1u8;
            ptr::write(dst.add(item_offset as usize).cast::<T>(), v);
        },
        None => unsafe {
            *dst = 0u8;
        },
    }
}

#[inline]
unsafe fn write_overflow_tuple<T>(dst: *mut u8, val_offset: u32, flag_offset: u32, res: (T, bool)) {
    unsafe {
        ptr::write(dst.add(val_offset as usize).cast::<T>(), res.0);
        ptr::write(dst.add(flag_offset as usize).cast::<bool>(), res.1);
    }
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

impl VirtualMachine<'_> {
    pub(in crate::image) fn exec_numeric_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: NumericPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            NumericPlan::PrimitiveDefault { size } => {
                if size > 0 {
                    unsafe { ptr::write_bytes(dst_ptr, 0, usize::from(size)) };
                }
                return Ok(());
            }
            NumericPlan::PrimitiveClone {
                size,
                fallback_import,
            } => {
                let Some((_, src_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                if size > 0 {
                    unsafe { ptr::copy_nonoverlapping(src_ptr, dst_ptr, usize::from(size)) };
                }
                self.exec_drop_register(base, args[0]);
                return Ok(());
            }
            NumericPlan::IntTryFrom {
                src_kind,
                dst_kind,
                payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let (signed_val, unsigned_val, is_signed) = match src_kind {
                    IntegerType::I8 => (unsafe { *src_ptr.cast::<i8>() } as i128, 0u128, true),
                    IntegerType::I16 => {
                        (unsafe { ptr::read(src_ptr.cast::<i16>()) } as i128, 0, true)
                    }
                    IntegerType::I32 => {
                        (unsafe { ptr::read(src_ptr.cast::<i32>()) } as i128, 0, true)
                    }
                    IntegerType::I64 => {
                        (unsafe { ptr::read(src_ptr.cast::<i64>()) } as i128, 0, true)
                    }
                    IntegerType::I128 => (unsafe { ptr::read(src_ptr.cast::<i128>()) }, 0, true),
                    IntegerType::Isize => (
                        unsafe { ptr::read(src_ptr.cast::<isize>()) } as i128,
                        0,
                        true,
                    ),
                    IntegerType::U8 => (0i128, unsafe { *src_ptr } as u128, false),
                    IntegerType::U16 => (
                        0,
                        unsafe { ptr::read(src_ptr.cast::<u16>()) } as u128,
                        false,
                    ),
                    IntegerType::U32 => (
                        0,
                        unsafe { ptr::read(src_ptr.cast::<u32>()) } as u128,
                        false,
                    ),
                    IntegerType::U64 => (
                        0,
                        unsafe { ptr::read(src_ptr.cast::<u64>()) } as u128,
                        false,
                    ),
                    IntegerType::U128 => (0, unsafe { ptr::read(src_ptr.cast::<u128>()) }, false),
                    IntegerType::Usize => (
                        0,
                        unsafe { ptr::read(src_ptr.cast::<usize>()) } as u128,
                        false,
                    ),
                };
                macro_rules! do_try_from {
                    ($t:ty, $dst_ptr:expr, $off:expr) => {{
                        let conv: Result<$t, TryFromIntError> = if is_signed {
                            try_from_signed(signed_val)
                        } else {
                            try_from_unsigned(unsigned_val)
                        };
                        match conv {
                            Ok(v) => unsafe {
                                ptr::write($dst_ptr.cast::<u32>(), 0u32);
                                ptr::write($dst_ptr.add($off as usize).cast::<$t>(), v);
                            },
                            Err(err) => {
                                let err_tag = match err {
                                    TryFromIntError::Underflow => 0u32,
                                    TryFromIntError::Overflow => 1u32,
                                };
                                unsafe {
                                    ptr::write($dst_ptr.cast::<u32>(), 1u32);
                                    ptr::write($dst_ptr.add($off as usize).cast::<u32>(), err_tag);
                                }
                            }
                        }
                    }};
                }
                dispatch_int!(dst_kind, do_try_from, dst_ptr, payload_offset);
                unsafe { self.mark_slot_init(base, dst) };
                return Ok(());
            }
            NumericPlan::IntTryFromFloat {
                src_f64,
                dst_kind,
                payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let value = if src_f64 {
                    unsafe { ptr::read(src_ptr.cast::<f64>()) }
                } else {
                    unsafe { ptr::read(src_ptr.cast::<f32>()) as f64 }
                };
                macro_rules! do_try_from_float {
                    ($t:ty, $dst_ptr:expr, $off:expr) => {{
                        match <$t as FloatToInt>::try_from_f64(value) {
                            Ok(v) => unsafe {
                                ptr::write($dst_ptr.cast::<u32>(), 0u32);
                                ptr::write($dst_ptr.add($off as usize).cast::<$t>(), v);
                            },
                            Err(err) => {
                                let err_tag = match err {
                                    TryFromFloatError::Nan => 0u32,
                                    TryFromFloatError::Infinite => 1u32,
                                    TryFromFloatError::OutOfRange => 2u32,
                                };
                                unsafe {
                                    ptr::write($dst_ptr.cast::<u32>(), 1u32);
                                    ptr::write($dst_ptr.add($off as usize).cast::<u32>(), err_tag);
                                }
                            }
                        }
                    }};
                }
                dispatch_int!(dst_kind, do_try_from_float, dst_ptr, payload_offset);
                unsafe { self.mark_slot_init(base, dst) };
                return Ok(());
            }
            NumericPlan::IntParse {
                dst_kind,
                payload_offset,
            } => {
                let s_ref = unsafe {
                    *base
                        .add(args[0].byte_offset as usize)
                        .cast::<crate::image::borrow::VmStrRef>()
                };
                let text = unsafe { s_ref.as_str() };
                macro_rules! do_parse_int {
                    ($t:ty, $dst_ptr:expr, $off:expr) => {{
                        match rils_stdlib::stdlib::num::parse_int::<$t>(text) {
                            Ok(v) => unsafe {
                                ptr::write($dst_ptr.cast::<u32>(), 0u32);
                                ptr::write($dst_ptr.add($off as usize).cast::<$t>(), v);
                            },
                            Err(err) => {
                                let err_tag = match err {
                                    rils_stdlib::stdlib::num::ParseIntError::Empty => 0u32,
                                    rils_stdlib::stdlib::num::ParseIntError::InvalidDigit => 1u32,
                                    rils_stdlib::stdlib::num::ParseIntError::PosOverflow => 2u32,
                                    rils_stdlib::stdlib::num::ParseIntError::NegOverflow => 3u32,
                                };
                                unsafe {
                                    ptr::write($dst_ptr.cast::<u32>(), 1u32);
                                    ptr::write($dst_ptr.add($off as usize).cast::<u32>(), err_tag);
                                }
                            }
                        }
                    }};
                }
                dispatch_int!(dst_kind, do_parse_int, dst_ptr, payload_offset);
                self.exec_drop_register(base, args[0]);
                unsafe { self.mark_slot_init(base, dst) };
                return Ok(());
            }
            _ => {}
        }

        match plan {
            NumericPlan::IntUnary {
                kind,
                op,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let r: $t = match op {
                            IntUnaryOp::WrappingNeg => a.wrapping_neg(),
                            IntUnaryOp::SaturatingNeg => IntMag::saturating_neg_m(a),
                            IntUnaryOp::SaturatingAbs => IntMag::saturating_abs_m(a),
                            IntUnaryOp::Abs => match IntMag::checked_abs_m(a) {
                                Some(v) => v,
                                None => {
                                    if self_is_ref {
                                        self.exec_drop_register(base, args[0]);
                                    }
                                    return Err(BytecodeError::new("integer overflow", span));
                                }
                            },
                            IntUnaryOp::SwapBytes => a.swap_bytes(),
                            IntUnaryOp::ReverseBits => a.reverse_bits(),
                        };
                        unsafe { ptr::write(dst_ptr.cast::<$t>(), r) };
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            NumericPlan::IntBinary {
                kind,
                op,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let b_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let b = unsafe { ptr::read(b_ptr.cast::<$t>()) };
                        let r: Result<$t, &'static str> = match op {
                            IntBinaryOp::WrappingAdd => Ok(a.wrapping_add(b)),
                            IntBinaryOp::WrappingSub => Ok(a.wrapping_sub(b)),
                            IntBinaryOp::WrappingMul => Ok(a.wrapping_mul(b)),
                            IntBinaryOp::SaturatingAdd => Ok(a.saturating_add(b)),
                            IntBinaryOp::SaturatingSub => Ok(a.saturating_sub(b)),
                            IntBinaryOp::SaturatingMul => Ok(a.saturating_mul(b)),
                            IntBinaryOp::DivEuclid => {
                                if b == 0 {
                                    Err("division by zero")
                                } else {
                                    a.checked_div_euclid(b).ok_or("integer overflow")
                                }
                            }
                            IntBinaryOp::RemEuclid => {
                                if b == 0 {
                                    Err("division by zero")
                                } else {
                                    a.checked_rem_euclid(b).ok_or("integer overflow")
                                }
                            }
                        };
                        match r {
                            Ok(v) => unsafe { ptr::write(dst_ptr.cast::<$t>(), v) },
                            Err(msg) => {
                                if self_is_ref {
                                    self.exec_drop_register(base, args[0]);
                                }
                                return Err(BytecodeError::new(msg, span));
                            }
                        }
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            NumericPlan::IntU32 {
                kind,
                op,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let b = unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<u32>()) };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let r: Result<$t, &'static str> = match op {
                            IntU32Op::WrappingPow => Ok(a.wrapping_pow(b)),
                            IntU32Op::WrappingShl => Ok(a.wrapping_shl(b)),
                            IntU32Op::WrappingShr => Ok(a.wrapping_shr(b)),
                            IntU32Op::SaturatingPow => Ok(a.saturating_pow(b)),
                            IntU32Op::RotateLeft => Ok(a.rotate_left(b)),
                            IntU32Op::RotateRight => Ok(a.rotate_right(b)),
                            IntU32Op::Pow => a.checked_pow(b).ok_or("integer overflow"),
                        };
                        match r {
                            Ok(v) => unsafe { ptr::write(dst_ptr.cast::<$t>(), v) },
                            Err(msg) => {
                                if self_is_ref {
                                    self.exec_drop_register(base, args[0]);
                                }
                                return Err(BytecodeError::new(msg, span));
                            }
                        }
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            NumericPlan::IntCheckedUnary {
                kind,
                op,
                item_offset,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let res = match op {
                            IntCheckedUnaryOp::CheckedNeg => a.checked_neg(),
                            IntCheckedUnaryOp::CheckedAbs => IntMag::checked_abs_m(a),
                        };
                        unsafe { write_opt_int(dst_ptr, item_offset, res) };
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
                unsafe { self.mark_slot_init(base, dst) };
            }
            NumericPlan::IntCheckedBinary {
                kind,
                op,
                item_offset,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let b_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let b = unsafe { ptr::read(b_ptr.cast::<$t>()) };
                        let res = match op {
                            IntCheckedBinaryOp::Add => a.checked_add(b),
                            IntCheckedBinaryOp::Sub => a.checked_sub(b),
                            IntCheckedBinaryOp::Mul => a.checked_mul(b),
                            IntCheckedBinaryOp::Div => a.checked_div(b),
                            IntCheckedBinaryOp::Rem => a.checked_rem(b),
                        };
                        unsafe { write_opt_int(dst_ptr, item_offset, res) };
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
                unsafe { self.mark_slot_init(base, dst) };
            }
            NumericPlan::IntCheckedU32 {
                kind,
                op,
                item_offset,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let b = unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<u32>()) };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let res = match op {
                            IntCheckedU32Op::Pow => a.checked_pow(b),
                            IntCheckedU32Op::Shl => a.checked_shl(b),
                            IntCheckedU32Op::Shr => a.checked_shr(b),
                        };
                        unsafe { write_opt_int(dst_ptr, item_offset, res) };
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
                unsafe { self.mark_slot_init(base, dst) };
            }
            NumericPlan::IntOverflowUnary {
                kind,
                op,
                val_offset,
                flag_offset,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let res = match op {
                            IntOverflowUnaryOp::OverflowingNeg => a.overflowing_neg(),
                            IntOverflowUnaryOp::OverflowingAbs => IntMag::overflowing_abs_m(a),
                        };
                        unsafe { write_overflow_tuple(dst_ptr, val_offset, flag_offset, res) };
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            NumericPlan::IntOverflowBinary {
                kind,
                op,
                val_offset,
                flag_offset,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let b_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let b = unsafe { ptr::read(b_ptr.cast::<$t>()) };
                        let res = match op {
                            IntOverflowBinaryOp::Add => a.overflowing_add(b),
                            IntOverflowBinaryOp::Sub => a.overflowing_sub(b),
                            IntOverflowBinaryOp::Mul => a.overflowing_mul(b),
                        };
                        unsafe { write_overflow_tuple(dst_ptr, val_offset, flag_offset, res) };
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            NumericPlan::IntOverflowU32 {
                kind,
                op,
                val_offset,
                flag_offset,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let b = unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<u32>()) };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let res = match op {
                            IntOverflowU32Op::Pow => a.overflowing_pow(b),
                            IntOverflowU32Op::Shl => a.overflowing_shl(b),
                            IntOverflowU32Op::Shr => a.overflowing_shr(b),
                        };
                        unsafe { write_overflow_tuple(dst_ptr, val_offset, flag_offset, res) };
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            NumericPlan::IntBitCount {
                kind,
                op,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        let r = match op {
                            IntBitCountOp::CountOnes => a.count_ones(),
                            IntBitCountOp::CountZeros => a.count_zeros(),
                            IntBitCountOp::LeadingZeros => a.leading_zeros(),
                            IntBitCountOp::TrailingZeros => a.trailing_zeros(),
                        };
                        unsafe { ptr::write(dst_ptr.cast::<u32>(), r) };
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            NumericPlan::IntToFloat {
                kind,
                to_f64,
                self_is_ref,
                fallback_import,
            } => {
                let Some(a_ptr) = resolve_self_ptr(self, base, args[0], self_is_ref) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                macro_rules! run {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(a_ptr.cast::<$t>()) };
                        if to_f64 {
                            unsafe { ptr::write(dst_ptr.cast::<f64>(), a as f64) };
                        } else {
                            unsafe { ptr::write(dst_ptr.cast::<f32>(), a as f32) };
                        }
                    }};
                }
                dispatch_int!(kind, run);
                if self_is_ref {
                    self.exec_drop_register(base, args[0]);
                }
            }
            NumericPlan::PrimitiveDefault { .. }
            | NumericPlan::PrimitiveClone { .. }
            | NumericPlan::IntTryFrom { .. }
            | NumericPlan::IntTryFromFloat { .. }
            | NumericPlan::IntParse { .. } => unreachable!(),
        }
        Ok(())
    }
}
