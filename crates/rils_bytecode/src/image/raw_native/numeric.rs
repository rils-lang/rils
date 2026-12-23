//! Tier 1 zero-boxing raw stubs for built-in integer, float, and Copy primitive intrinsics.

use crate::{
    image::{LayoutTable, VmLayoutKind, vm_op::SlotRef},
    types::{FloatType, IntegerType},
};

#[derive(Clone, Copy)]
pub(in crate::image) enum NumericPlan {
    IntUnary {
        kind: IntegerType,
        op: IntUnaryOp,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntBinary {
        kind: IntegerType,
        op: IntBinaryOp,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntU32 {
        kind: IntegerType,
        op: IntU32Op,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntCheckedUnary {
        kind: IntegerType,
        op: IntCheckedUnaryOp,
        item_offset: u32,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntCheckedBinary {
        kind: IntegerType,
        op: IntCheckedBinaryOp,
        item_offset: u32,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntCheckedU32 {
        kind: IntegerType,
        op: IntCheckedU32Op,
        item_offset: u32,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntOverflowUnary {
        kind: IntegerType,
        op: IntOverflowUnaryOp,
        val_offset: u32,
        flag_offset: u32,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntOverflowBinary {
        kind: IntegerType,
        op: IntOverflowBinaryOp,
        val_offset: u32,
        flag_offset: u32,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntOverflowU32 {
        kind: IntegerType,
        op: IntOverflowU32Op,
        val_offset: u32,
        flag_offset: u32,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntBitCount {
        kind: IntegerType,
        op: IntBitCountOp,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntToFloat {
        kind: IntegerType,
        to_f64: bool,
        self_is_ref: bool,
        fallback_import: u32,
    },
    IntTryFrom {
        src_kind: IntegerType,
        dst_kind: IntegerType,
        payload_offset: u32,
    },
    IntTryFromFloat {
        src_f64: bool,
        dst_kind: IntegerType,
        payload_offset: u32,
    },
    IntParse {
        dst_kind: IntegerType,
        payload_offset: u32,
    },
    PrimitiveDefault {
        size: u8,
    },
    PrimitiveClone {
        size: u8,
        fallback_import: u32,
    },
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntUnaryOp {
    WrappingNeg,
    SaturatingNeg,
    SaturatingAbs,
    Abs,
    SwapBytes,
    ReverseBits,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntBinaryOp {
    WrappingAdd,
    WrappingSub,
    WrappingMul,
    SaturatingAdd,
    SaturatingSub,
    SaturatingMul,
    DivEuclid,
    RemEuclid,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntU32Op {
    WrappingPow,
    WrappingShl,
    WrappingShr,
    SaturatingPow,
    RotateLeft,
    RotateRight,
    Pow,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntCheckedUnaryOp {
    CheckedNeg,
    CheckedAbs,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntCheckedBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntCheckedU32Op {
    Pow,
    Shl,
    Shr,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntOverflowUnaryOp {
    OverflowingNeg,
    OverflowingAbs,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntOverflowBinaryOp {
    Add,
    Sub,
    Mul,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntOverflowU32Op {
    Pow,
    Shl,
    Shr,
}

#[derive(Clone, Copy)]
pub(in crate::image) enum IntBitCountOp {
    CountOnes,
    CountZeros,
    LeadingZeros,
    TrailingZeros,
}

fn unwrap_int_arg(slot: SlotRef, layouts: &LayoutTable) -> Option<(IntegerType, bool)> {
    match layouts.get(slot.layout_id).kind {
        VmLayoutKind::Integer(kind) => Some((kind, false)),
        VmLayoutKind::VmRef { inner, .. } => match layouts.get(inner).kind {
            VmLayoutKind::Integer(kind) => Some((kind, true)),
            _ => None,
        },
        _ => None,
    }
}

fn option_item_offset(
    dst: SlotRef,
    expected_kind: IntegerType,
    layouts: &LayoutTable,
) -> Option<u32> {
    let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
        return None;
    };
    matches!(layouts.get(item).kind, VmLayoutKind::Integer(k) if k == expected_kind)
        .then_some(item_offset)
}

fn overflow_tuple_offsets(
    dst: SlotRef,
    expected_kind: IntegerType,
    layouts: &LayoutTable,
) -> Option<(u32, u32)> {
    let VmLayoutKind::Tuple { fields, .. } = &layouts.get(dst.layout_id).kind else {
        return None;
    };
    if fields.len() != 2 {
        return None;
    }
    let ok0 = matches!(layouts.get(fields[0].layout_id).kind, VmLayoutKind::Integer(k) if k == expected_kind);
    let ok1 = matches!(layouts.get(fields[1].layout_id).kind, VmLayoutKind::Bool);
    (ok0 && ok1).then_some((fields[0].offset, fields[1].offset))
}

pub(in crate::image) fn link_numeric(
    symbol: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<NumericPlan> {
    // Primitive Default::default() / Clone::clone(&self) for bitwise-Copy scalar types.
    if let Some((owner, member)) = rils_builtins::native_member_owner(symbol) {
        let owner_name = owner.path.rsplit("::").next().unwrap_or(owner.path);
        if member.name == "default"
            && (owner_name == "Default" || member.trait_name == Some("Default"))
            && args.is_empty()
        {
            let layout = layouts.get(dst.layout_id);
            if matches!(
                layout.kind,
                VmLayoutKind::Integer(_)
                    | VmLayoutKind::Float(_)
                    | VmLayoutKind::Bool
                    | VmLayoutKind::Char
                    | VmLayoutKind::Unit
            ) && layout.size <= 16
            {
                return Some(NumericPlan::PrimitiveDefault {
                    size: layout.size as u8,
                });
            }
        }
        if member.name == "from_str"
            && member.trait_name == Some("FromStr")
            && args.len() == 1
            && matches!(layouts.get(args[0].layout_id).kind, VmLayoutKind::StrRef)
            && let VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } = layouts.get(dst.layout_id).kind
            && let VmLayoutKind::Integer(dst_kind) = layouts.get(ok).kind
        {
            let err_layout = layouts.get(err);
            let err_ok = matches!(
                &err_layout.kind,
                VmLayoutKind::Variant { name, variants, .. }
                    if (name == "ParseIntError" || name == "core::num::ParseIntError")
                        && variants.len() == 4
            ) && err_layout.size == 4
                && err_layout.is_bitwise_copy();
            if err_ok {
                return Some(NumericPlan::IntParse {
                    dst_kind,
                    payload_offset,
                });
            }
        }
        if member.name == "clone"
            && (owner_name == "Clone" || member.trait_name == Some("Clone"))
            && args.len() == 1
        {
            let VmLayoutKind::VmRef { inner, .. } = layouts.get(args[0].layout_id).kind else {
                return None;
            };
            let dst_layout = layouts.get(dst.layout_id);
            if inner == dst.layout_id
                && dst_layout.is_bitwise_copy()
                && dst_layout.size <= 16
                && matches!(
                    dst_layout.kind,
                    VmLayoutKind::Integer(_)
                        | VmLayoutKind::Float(_)
                        | VmLayoutKind::Bool
                        | VmLayoutKind::Char
                        | VmLayoutKind::Unit
                )
            {
                return Some(NumericPlan::PrimitiveClone {
                    size: dst_layout.size as u8,
                    fallback_import,
                });
            }
        }
    }

    let (intrinsic, target_int) = rils_builtins::intrinsic_by_symbol(symbol)?;
    let name = intrinsic.name;

    // Integer associated functions:
    // - `T::try_from(value)` -> `Result<T, TryFromIntError>`
    // - `T::try_from_f32(value)` / `T::try_from_f64(value)` -> `Result<T, TryFromFloatError>`
    if name == "try_from" {
        let dst_kind = target_int?;
        if args.len() != 1 {
            return None;
        }
        let VmLayoutKind::Integer(src_kind) = layouts.get(args[0].layout_id).kind else {
            return None;
        };
        let VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } = layouts.get(dst.layout_id).kind
        else {
            return None;
        };
        let err_layout = layouts.get(err);
        let err_ok = matches!(
            &err_layout.kind,
            VmLayoutKind::Variant { name, variants, .. }
                if (name == "TryFromIntError" || name == "core::num::TryFromIntError")
                    && variants.len() == 2
        ) && err_layout.size == 4
            && err_layout.is_bitwise_copy();
        if !matches!(layouts.get(ok).kind, VmLayoutKind::Integer(k) if k == dst_kind) || !err_ok {
            return None;
        }
        return Some(NumericPlan::IntTryFrom {
            src_kind,
            dst_kind,
            payload_offset,
        });
    }
    if matches!(name, "try_from_f32" | "try_from_f64") {
        let dst_kind = target_int?;
        if args.len() != 1 {
            return None;
        }
        let src_f64 = name == "try_from_f64";
        let expected_src = if src_f64 {
            FloatType::F64
        } else {
            FloatType::F32
        };
        if !matches!(layouts.get(args[0].layout_id).kind, VmLayoutKind::Float(k) if k == expected_src)
        {
            return None;
        }
        let VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } = layouts.get(dst.layout_id).kind
        else {
            return None;
        };
        let err_layout = layouts.get(err);
        let err_ok = matches!(
            &err_layout.kind,
            VmLayoutKind::Variant { name, variants, .. }
                if (name == "TryFromFloatError" || name == "core::num::TryFromFloatError")
                    && variants.len() == 3
        ) && err_layout.size == 4
            && err_layout.is_bitwise_copy();
        if !matches!(layouts.get(ok).kind, VmLayoutKind::Integer(k) if k == dst_kind) || !err_ok {
            return None;
        }
        return Some(NumericPlan::IntTryFromFloat {
            src_f64,
            dst_kind,
            payload_offset,
        });
    }

    if args.is_empty() {
        return None;
    }

    // Integer method intrinsics.
    if let Some((kind, self_is_ref)) = unwrap_int_arg(args[0], layouts) {
        if args.len() == 1 {
            if let Some(op) = match name {
                "wrapping_neg" => Some(IntUnaryOp::WrappingNeg),
                "saturating_neg" => Some(IntUnaryOp::SaturatingNeg),
                "saturating_abs" => Some(IntUnaryOp::SaturatingAbs),
                "abs" => Some(IntUnaryOp::Abs),
                "swap_bytes" => Some(IntUnaryOp::SwapBytes),
                "reverse_bits" => Some(IntUnaryOp::ReverseBits),
                _ => None,
            } {
                if matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Integer(k) if k == kind)
                {
                    return Some(NumericPlan::IntUnary {
                        kind,
                        op,
                        self_is_ref,
                        fallback_import,
                    });
                }
            }
            if let Some(op) = match name {
                "checked_neg" => Some(IntCheckedUnaryOp::CheckedNeg),
                "checked_abs" => Some(IntCheckedUnaryOp::CheckedAbs),
                _ => None,
            } {
                let item_offset = option_item_offset(dst, kind, layouts)?;
                return Some(NumericPlan::IntCheckedUnary {
                    kind,
                    op,
                    item_offset,
                    self_is_ref,
                    fallback_import,
                });
            }
            if let Some(op) = match name {
                "overflowing_neg" => Some(IntOverflowUnaryOp::OverflowingNeg),
                "overflowing_abs" => Some(IntOverflowUnaryOp::OverflowingAbs),
                _ => None,
            } {
                let (val_offset, flag_offset) = overflow_tuple_offsets(dst, kind, layouts)?;
                return Some(NumericPlan::IntOverflowUnary {
                    kind,
                    op,
                    val_offset,
                    flag_offset,
                    self_is_ref,
                    fallback_import,
                });
            }
            if let Some(op) = match name {
                "count_ones" => Some(IntBitCountOp::CountOnes),
                "count_zeros" => Some(IntBitCountOp::CountZeros),
                "leading_zeros" => Some(IntBitCountOp::LeadingZeros),
                "trailing_zeros" => Some(IntBitCountOp::TrailingZeros),
                _ => None,
            } {
                if matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::Integer(IntegerType::U32)
                ) {
                    return Some(NumericPlan::IntBitCount {
                        kind,
                        op,
                        self_is_ref,
                        fallback_import,
                    });
                }
            }
            if name == "to_f32"
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::Float(FloatType::F32)
                )
            {
                return Some(NumericPlan::IntToFloat {
                    kind,
                    to_f64: false,
                    self_is_ref,
                    fallback_import,
                });
            }
            if name == "to_f64"
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::Float(FloatType::F64)
                )
            {
                return Some(NumericPlan::IntToFloat {
                    kind,
                    to_f64: true,
                    self_is_ref,
                    fallback_import,
                });
            }
        } else if args.len() == 2 {
            let rhs_same = matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Integer(k) if k == kind);
            let rhs_u32 = matches!(
                layouts.get(args[1].layout_id).kind,
                VmLayoutKind::Integer(IntegerType::U32)
            );
            if rhs_same {
                if let Some(op) = match name {
                    "wrapping_add" => Some(IntBinaryOp::WrappingAdd),
                    "wrapping_sub" => Some(IntBinaryOp::WrappingSub),
                    "wrapping_mul" => Some(IntBinaryOp::WrappingMul),
                    "saturating_add" => Some(IntBinaryOp::SaturatingAdd),
                    "saturating_sub" => Some(IntBinaryOp::SaturatingSub),
                    "saturating_mul" => Some(IntBinaryOp::SaturatingMul),
                    "div_euclid" => Some(IntBinaryOp::DivEuclid),
                    "rem_euclid" => Some(IntBinaryOp::RemEuclid),
                    _ => None,
                } && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Integer(k) if k == kind)
                {
                    return Some(NumericPlan::IntBinary {
                        kind,
                        op,
                        self_is_ref,
                        fallback_import,
                    });
                }
                if let Some(op) = match name {
                    "checked_add" => Some(IntCheckedBinaryOp::Add),
                    "checked_sub" => Some(IntCheckedBinaryOp::Sub),
                    "checked_mul" => Some(IntCheckedBinaryOp::Mul),
                    "checked_div" => Some(IntCheckedBinaryOp::Div),
                    "checked_rem" => Some(IntCheckedBinaryOp::Rem),
                    _ => None,
                } {
                    let item_offset = option_item_offset(dst, kind, layouts)?;
                    return Some(NumericPlan::IntCheckedBinary {
                        kind,
                        op,
                        item_offset,
                        self_is_ref,
                        fallback_import,
                    });
                }
                if let Some(op) = match name {
                    "overflowing_add" => Some(IntOverflowBinaryOp::Add),
                    "overflowing_sub" => Some(IntOverflowBinaryOp::Sub),
                    "overflowing_mul" => Some(IntOverflowBinaryOp::Mul),
                    _ => None,
                } {
                    let (val_offset, flag_offset) = overflow_tuple_offsets(dst, kind, layouts)?;
                    return Some(NumericPlan::IntOverflowBinary {
                        kind,
                        op,
                        val_offset,
                        flag_offset,
                        self_is_ref,
                        fallback_import,
                    });
                }
            }
            if rhs_u32 {
                if let Some(op) = match name {
                    "wrapping_pow" => Some(IntU32Op::WrappingPow),
                    "wrapping_shl" => Some(IntU32Op::WrappingShl),
                    "wrapping_shr" => Some(IntU32Op::WrappingShr),
                    "saturating_pow" => Some(IntU32Op::SaturatingPow),
                    "rotate_left" => Some(IntU32Op::RotateLeft),
                    "rotate_right" => Some(IntU32Op::RotateRight),
                    "pow" => Some(IntU32Op::Pow),
                    _ => None,
                } && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Integer(k) if k == kind)
                {
                    return Some(NumericPlan::IntU32 {
                        kind,
                        op,
                        self_is_ref,
                        fallback_import,
                    });
                }
                if let Some(op) = match name {
                    "checked_pow" => Some(IntCheckedU32Op::Pow),
                    "checked_shl" => Some(IntCheckedU32Op::Shl),
                    "checked_shr" => Some(IntCheckedU32Op::Shr),
                    _ => None,
                } {
                    let item_offset = option_item_offset(dst, kind, layouts)?;
                    return Some(NumericPlan::IntCheckedU32 {
                        kind,
                        op,
                        item_offset,
                        self_is_ref,
                        fallback_import,
                    });
                }
                if let Some(op) = match name {
                    "overflowing_pow" => Some(IntOverflowU32Op::Pow),
                    "overflowing_shl" => Some(IntOverflowU32Op::Shl),
                    "overflowing_shr" => Some(IntOverflowU32Op::Shr),
                    _ => None,
                } {
                    let (val_offset, flag_offset) = overflow_tuple_offsets(dst, kind, layouts)?;
                    return Some(NumericPlan::IntOverflowU32 {
                        kind,
                        op,
                        val_offset,
                        flag_offset,
                        self_is_ref,
                        fallback_import,
                    });
                }
            }
        }
        return None;
    }

    None
}

mod exec;
