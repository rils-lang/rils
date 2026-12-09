//! Tier 2/3 link-time specialized raw plans for `Option<T>` and `Result<T, E>`,
//! including zero-`Value` re-entrant higher-order callbacks (`map`, `and_then`, `or_else`, `filter`).

use rils_frontend::format::FormatSpec;
use rils_native::LayoutId;

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine,
    bridge::{self, SlotReadMode},
    raw_ops,
    vm_op::SlotRef,
};

mod option;
mod result;

#[derive(Clone, Copy)]
pub(in crate::image) enum OptionResultPlan {
    // --- Option<T> ---
    OptionDefault,
    OptionIsSome {
        fallback_import: u32,
    },
    OptionIsNone {
        fallback_import: u32,
    },
    OptionUnwrap {
        item_offset: u32,
        item_size: u32,
    },
    OptionExpect {
        item_offset: u32,
        item_size: u32,
    },
    OptionUnwrapOr {
        item_offset: u32,
        item_size: u32,
    },
    OptionUnwrapOrElse {
        item_offset: u32,
        item_size: u32,
    },
    OptionOkOr {
        item_offset: u32,
        item_size: u32,
        res_payload_offset: u32,
    },
    OptionOkOrElse {
        item_offset: u32,
        item_size: u32,
        res_payload_offset: u32,
    },
    OptionZip {
        left_offset: u32,
        left_size: u32,
        right_offset: u32,
        right_size: u32,
        dst_item_offset: u32,
        dst_field0_offset: u32,
        dst_field1_offset: u32,
    },
    OptionIsSomeAnd {
        src_item: LayoutId,
        src_item_offset: u32,
    },
    OptionTake {
        inner: LayoutId,
        item_offset: u32,
        item_size: u32,
        fallback_import: u32,
    },
    OptionReplace {
        inner: LayoutId,
        item_offset: u32,
        item_size: u32,
        fallback_import: u32,
    },
    OptionOr,
    OptionXor,
    OptionMap {
        src_item: LayoutId,
        src_item_offset: u32,
        dst_item_offset: u32,
    },
    OptionMapOr {
        src_item: LayoutId,
        src_item_offset: u32,
    },
    OptionMapOrElse {
        src_item: LayoutId,
        src_item_offset: u32,
    },
    OptionAndThen {
        src_item: LayoutId,
        src_item_offset: u32,
    },
    OptionOrElse,
    OptionFilter {
        item_offset: u32,
    },

    // --- Result<T, E> ---
    ResultIsOk {
        fallback_import: u32,
    },
    ResultIsErr {
        fallback_import: u32,
    },
    ResultOk {
        res_payload_offset: u32,
        ok_size: u32,
        opt_item_offset: u32,
    },
    ResultErr {
        res_payload_offset: u32,
        err_size: u32,
        opt_item_offset: u32,
    },
    ResultUnwrap {
        payload_offset: u32,
        ok_size: u32,
        err_layout: LayoutId,
    },
    ResultExpect {
        payload_offset: u32,
        ok_size: u32,
        err_layout: LayoutId,
    },
    ResultUnwrapErr {
        payload_offset: u32,
        err_size: u32,
        ok_layout: LayoutId,
    },
    ResultExpectErr {
        payload_offset: u32,
        err_size: u32,
        ok_layout: LayoutId,
    },
    ResultUnwrapOr {
        payload_offset: u32,
        ok_size: u32,
    },
    ResultUnwrapOrElse {
        payload_offset: u32,
        ok_size: u32,
        err_layout: LayoutId,
    },
    ResultIsOkAnd {
        src_ok: LayoutId,
        src_payload_offset: u32,
    },
    ResultIsErrAnd {
        src_err: LayoutId,
        src_payload_offset: u32,
    },
    ResultMap {
        src_ok: LayoutId,
        src_err_size: u32,
        src_payload_offset: u32,
        dst_payload_offset: u32,
    },
    ResultMapOr {
        src_ok: LayoutId,
        src_payload_offset: u32,
    },
    ResultMapOrElse {
        src_ok: LayoutId,
        src_err: LayoutId,
        src_payload_offset: u32,
    },
    ResultMapErr {
        src_err: LayoutId,
        src_ok_size: u32,
        src_payload_offset: u32,
        dst_payload_offset: u32,
    },
    ResultAndThen {
        src_ok: LayoutId,
        src_err_size: u32,
        src_payload_offset: u32,
        dst_payload_offset: u32,
    },
    ResultOrElse {
        src_err: LayoutId,
        src_ok_size: u32,
        src_payload_offset: u32,
        dst_payload_offset: u32,
    },
}

pub(in crate::image) fn link_option_result(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<OptionResultPlan> {
    match owner_name {
        "Option" => option::link_option(member_name, dst, args, layouts, fallback_import),
        "Result" => result::link_result(member_name, dst, args, layouts, fallback_import),
        _ => None,
    }
}

#[inline]
pub(super) unsafe fn clear_slot_bits(base: *mut u8, slot: SlotRef) {
    if slot.drop_bit_len > 0 {
        unsafe {
            raw_ops::bits_clear_range(base.cast::<u64>(), slot.drop_bit_start, slot.drop_bit_len);
        }
    }
}

impl VirtualMachine<'_> {
    pub(super) fn format_raw_display(
        &mut self,
        ptr: *const u8,
        layout_id: LayoutId,
        span: Span,
    ) -> Result<String, BytecodeError> {
        let value = unsafe {
            bridge::slot_to_value_mode(ptr, layout_id, SlotReadMode::Snapshot, self.linked)
        }
        .map_err(|msg| BytecodeError::new(msg, span))?;
        self.format_value(&value, &FormatSpec::default(), span)
    }

    pub(in crate::image) fn exec_option_result_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: OptionResultPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        match plan {
            OptionResultPlan::OptionDefault
            | OptionResultPlan::OptionIsSome { .. }
            | OptionResultPlan::OptionIsNone { .. }
            | OptionResultPlan::OptionUnwrap { .. }
            | OptionResultPlan::OptionExpect { .. }
            | OptionResultPlan::OptionUnwrapOr { .. }
            | OptionResultPlan::OptionUnwrapOrElse { .. }
            | OptionResultPlan::OptionOkOr { .. }
            | OptionResultPlan::OptionOkOrElse { .. }
            | OptionResultPlan::OptionZip { .. }
            | OptionResultPlan::OptionIsSomeAnd { .. }
            | OptionResultPlan::OptionTake { .. }
            | OptionResultPlan::OptionReplace { .. }
            | OptionResultPlan::OptionOr
            | OptionResultPlan::OptionXor
            | OptionResultPlan::OptionMap { .. }
            | OptionResultPlan::OptionMapOr { .. }
            | OptionResultPlan::OptionMapOrElse { .. }
            | OptionResultPlan::OptionAndThen { .. }
            | OptionResultPlan::OptionOrElse
            | OptionResultPlan::OptionFilter { .. } => {
                self.exec_option_raw(base, dst, plan, args, span)
            }
            _ => self.exec_result_raw(base, dst, plan, args, span),
        }
    }
}
