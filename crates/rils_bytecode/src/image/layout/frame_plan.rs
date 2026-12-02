//! Per-function linear stack frame layout (`FramePlan`) built at link time.

use std::mem::{align_of, size_of};

use rils_native::LayoutId;

use super::table::LayoutTable;
use crate::image::{BytecodeError, BytecodeFunction, Instruction, Span};

/// Physical placement of a single local or register slot inside a linear VM stack frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotPlan {
    pub byte_offset: u32,
    pub layout_id: LayoutId,
    pub drop_bit_start: u16,
    pub drop_bit_len: u16,
    /// Index into the frame's `BorrowHeaders` table, or `u16::MAX` if never borrowed.
    pub borrow_header_index: u16,
    /// `true` when captured by a nested closure; the slot stores an 8-byte `CaptureCell` handle.
    pub captured: bool,
}

/// Entry in a function's reverse-declaration-order local destructor schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropLocalEntry {
    pub local: u32,
    pub byte_offset: u32,
    pub layout_id: LayoutId,
    pub drop_bit_start: u16,
    pub drop_bit_len: u16,
    pub captured: bool,
}

/// Deterministic, 16-byte-aligned linear frame plan computed once per function at link time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FramePlan {
    pub total_bytes: u32,
    pub drop_flag_words: u16,
    pub borrow_header_count: u16,
    pub drop_flags_offset: u32,
    pub borrow_headers_offset: u32,
    pub local_slots: Box<[SlotPlan]>,
    pub register_slots: Box<[SlotPlan]>,
    pub param_slots: Box<[u32]>,
    pub reverse_drop_order: Box<[DropLocalEntry]>,
}

impl FramePlan {
    pub(in crate::image) fn build(
        function: &BytecodeFunction,
        layouts: &LayoutTable,
    ) -> Result<Self, BytecodeError> {
        let mut borrowed_locals = vec![false; function.local_count];
        for item in &function.instructions {
            match &item.instruction {
                Instruction::BorrowLocal { local, .. } => {
                    if let Some(slot) = borrowed_locals.get_mut(*local) {
                        *slot = true;
                    }
                }
                Instruction::BorrowPlace { place, .. } => {
                    if let Some(slot) = borrowed_locals.get_mut(place.local) {
                        *slot = true;
                    }
                }
                _ => {}
            }
        }

        let mut is_captured = vec![false; function.local_count];
        for &local in &function.captured_locals {
            if let Some(slot) = is_captured.get_mut(local) {
                *slot = true;
            }
        }
        // Incoming closure capture parameters (0..capture_count) also hold CaptureCell handles.
        for slot in is_captured.iter_mut().take(function.capture_count) {
            *slot = true;
        }

        // First pass: resolve layout IDs, drop-bit spans, and borrow-header indices.
        let mut total_drop_bits: u16 = 0;
        let mut borrow_header_count: u16 = 0;
        let mut local_specs = Vec::with_capacity(function.local_count);
        for local in 0..function.local_count {
            let ty = &function.local_types[local];
            let layout_id = layouts.layout_id(ty).ok_or_else(|| {
                BytecodeError::new(
                    format!("missing layout for local type `{ty}`"),
                    function.span,
                )
            })?;
            let layout = layouts.get(layout_id);
            let captured = is_captured[local];
            let drop_bit_len = if captured { 1 } else { layout.drop_bits };
            let drop_bit_start = if drop_bit_len > 0 {
                let start = total_drop_bits;
                total_drop_bits = total_drop_bits.checked_add(drop_bit_len).ok_or_else(|| {
                    BytecodeError::new(
                        format!(
                            "function `{}` exceeds drop-flag bit capacity",
                            function.name
                        ),
                        function.span,
                    )
                })?;
                start
            } else {
                0
            };
            let borrow_header_index = if !captured && borrowed_locals[local] {
                let index = borrow_header_count;
                borrow_header_count = borrow_header_count.checked_add(1).ok_or_else(|| {
                    BytecodeError::new(
                        format!(
                            "function `{}` exceeds borrow-header capacity",
                            function.name
                        ),
                        function.span,
                    )
                })?;
                if borrow_header_count == u16::MAX {
                    return Err(BytecodeError::new(
                        format!(
                            "function `{}` exceeds borrow-header capacity",
                            function.name
                        ),
                        function.span,
                    ));
                }
                index
            } else {
                u16::MAX
            };
            local_specs.push((
                layout_id,
                drop_bit_start,
                drop_bit_len,
                borrow_header_index,
                captured,
            ));
        }

        let mut register_specs = Vec::with_capacity(function.register_count);
        for register in 0..function.register_count {
            let ty = &function.register_types[register];
            let layout_id = layouts.layout_id(ty).ok_or_else(|| {
                BytecodeError::new(
                    format!("missing layout for register type `{ty}`"),
                    function.span,
                )
            })?;
            let layout = layouts.get(layout_id);
            let drop_bit_len = layout.drop_bits;
            let drop_bit_start = if drop_bit_len > 0 {
                let start = total_drop_bits;
                total_drop_bits = total_drop_bits.checked_add(drop_bit_len).ok_or_else(|| {
                    BytecodeError::new(
                        format!(
                            "function `{}` exceeds drop-flag bit capacity",
                            function.name
                        ),
                        function.span,
                    )
                })?;
                start
            } else {
                0
            };
            register_specs.push((layout_id, drop_bit_start, drop_bit_len));
        }

        // Second pass: lay out frame regions in order:
        // 1. DropFlagWords ([u64; drop_flag_words]) at offset 0
        // 2. BorrowHeaders ([BorrowHeader; borrow_header_count], 8 B each)
        // 3. Locals (including captures and params)
        // 4. Registers / temporaries
        let drop_flag_words = total_drop_bits.div_ceil(64);
        let drop_flags_offset = 0u32;
        let mut cursor = u32::from(drop_flag_words)
            .checked_mul(8)
            .ok_or_else(|| BytecodeError::new("frame size overflow", function.span))?;

        let borrow_headers_offset = align_up(cursor, 8, function.span)?;
        cursor = borrow_headers_offset
            .checked_add(
                u32::from(borrow_header_count)
                    .checked_mul(8)
                    .ok_or_else(|| BytecodeError::new("frame size overflow", function.span))?,
            )
            .ok_or_else(|| BytecodeError::new("frame size overflow", function.span))?;

        let mut local_slots = Vec::with_capacity(function.local_count);
        for (layout_id, drop_bit_start, drop_bit_len, borrow_header_index, captured) in local_specs
        {
            let (size, align) = if captured {
                (size_of::<usize>() as u32, align_of::<usize>() as u32)
            } else {
                let layout = layouts.get(layout_id);
                (layout.size, u32::from(layout.align))
            };
            let byte_offset = align_up(cursor, align, function.span)?;
            cursor = byte_offset
                .checked_add(size)
                .ok_or_else(|| BytecodeError::new("frame size overflow", function.span))?;
            local_slots.push(SlotPlan {
                byte_offset,
                layout_id,
                drop_bit_start,
                drop_bit_len,
                borrow_header_index,
                captured,
            });
        }

        let mut register_slots = Vec::with_capacity(function.register_count);
        for (layout_id, drop_bit_start, drop_bit_len) in register_specs {
            let layout = layouts.get(layout_id);
            let byte_offset = align_up(cursor, u32::from(layout.align), function.span)?;
            cursor = byte_offset
                .checked_add(layout.size)
                .ok_or_else(|| BytecodeError::new("frame size overflow", function.span))?;
            register_slots.push(SlotPlan {
                byte_offset,
                layout_id,
                drop_bit_start,
                drop_bit_len,
                borrow_header_index: u16::MAX,
                captured: false,
            });
        }

        let total_bytes = align_up(cursor, 16, function.span)?;
        let param_slots = (0..function.parameter_count)
            .map(|param| local_slots[function.capture_count + param].byte_offset)
            .collect::<Vec<_>>()
            .into_boxed_slice();

        let reverse_drop_order = local_slots
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, slot)| slot.drop_bit_len > 0)
            .map(|(local, slot)| DropLocalEntry {
                local: local as u32,
                byte_offset: slot.byte_offset,
                layout_id: slot.layout_id,
                drop_bit_start: slot.drop_bit_start,
                drop_bit_len: slot.drop_bit_len,
                captured: slot.captured,
            })
            .collect::<Vec<_>>()
            .into_boxed_slice();

        Ok(Self {
            total_bytes,
            drop_flag_words,
            borrow_header_count,
            drop_flags_offset,
            borrow_headers_offset,
            local_slots: local_slots.into_boxed_slice(),
            register_slots: register_slots.into_boxed_slice(),
            param_slots,
            reverse_drop_order,
        })
    }
}

fn align_up(offset: u32, align: u32, span: Span) -> Result<u32, BytecodeError> {
    let align = align.max(1);
    debug_assert!(align.is_power_of_two());
    let mask = align - 1;
    offset
        .checked_add(mask)
        .map(|value| value & !mask)
        .ok_or_else(|| BytecodeError::new("frame size overflow", span))
}
