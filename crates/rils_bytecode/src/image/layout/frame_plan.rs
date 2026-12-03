//! Per-function linear stack frame layout (`FramePlan`) built at link time.

use std::mem::{align_of, size_of};

use rils_native::LayoutId;

use super::table::{BorrowNodeSpec, LayoutTable, VmLayoutKind};
use crate::image::{BytecodeError, BytecodeFunction, Instruction, Span};

/// Backing storage strategy for a local slot inside a linear VM stack frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalStorageKind {
    /// Value bytes live directly inline inside the linear stack frame.
    Inline,
    /// Local is captured by a nested closure; slot stores an 8-byte `Rc<CaptureCell>`.
    Captured,
    /// Local aliases a module-level `const`/`static` slot; frame slot stores its `u32` index.
    ModuleSlot,
}

/// Physical placement of a single local, temporary, or register slot inside a linear VM stack frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotPlan {
    pub byte_offset: u32,
    pub layout_id: LayoutId,
    pub drop_bit_start: u16,
    pub drop_bit_len: u16,
    /// Starting index into the frame's `BorrowHeaders` table, or `u16::MAX` if never borrowed.
    pub borrow_header_index: u16,
    /// `true` when captured by a nested closure; the slot stores an 8-byte `CaptureCell` handle.
    pub captured: bool,
    pub storage_kind: LocalStorageKind,
}

/// Entry in a function's reverse-declaration-order destructor schedule.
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
    pub borrow_node_specs: Box<[BorrowNodeSpec]>,
    pub local_slots: Box<[SlotPlan]>,
    pub register_slots: Box<[SlotPlan]>,
    pub temp_slots: Box<[SlotPlan]>,
    pub param_slots: Box<[u32]>,
    pub reverse_drop_order: Box<[DropLocalEntry]>,
    pub reverse_register_drops: Box<[DropLocalEntry]>,
    pub reverse_temp_drops: Box<[DropLocalEntry]>,
    pub return_layout: LayoutId,
    pub local_mutability: Box<[bool]>,
    pub capture_count: usize,
    pub parameter_count: usize,
    /// `true` when the function has no captures, drop bits, borrow headers, or callable capability
    /// checks, and all parameters and return value are inline bitwise-Copy without references.
    pub is_trivial_copy_frame: bool,
    /// `true` when the function has at most 1 drop word (captures only), no borrow headers, no
    /// callable param checks, no register/temp drops, and inline bitwise-Copy params + return.
    pub is_fast_closure_frame: bool,
    /// `true` when the function has no captures, 1 drop word containing only inline `VmRef` slots,
    /// no borrow headers, no callable param checks, no temp drops, inline Copy/`VmRef` params, and
    /// trivial-Copy return.
    pub is_fast_ref_frame: bool,
    /// Precomputed initial drop-flag word (`u64`) for fast-entry frames (`is_fast_ref_frame` or
    /// `is_fast_closure_frame`).
    pub fast_entry_drop_mask: u64,
    /// Reverse-order `(byte_offset, drop_bit_start)` list dropped inline on fast return for
    /// `is_fast_closure_frame` (`Rc<CaptureCell>`) or `is_fast_ref_frame` (`VmRef`).
    pub fast_drop_offsets: Box<[(u32, u16)]>,
    pub has_callable_param_checks: bool,
}

impl FramePlan {
    pub(in crate::image) fn build(
        function: &BytecodeFunction,
        layouts: &LayoutTable,
    ) -> Result<Self, BytecodeError> {
        let mut borrowed_locals = vec![false; function.local_count];
        let mut module_bound = vec![false; function.local_count];
        let mut iterator_regs = vec![false; function.register_count];
        let mut used_regs = vec![false; function.register_count];
        let mut temp_sources = Vec::new();
        for item in &function.instructions {
            item.instruction.visit_non_drop_registers(|reg| {
                if let Some(slot) = used_regs.get_mut(reg) {
                    *slot = true;
                }
            });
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
                Instruction::BindModuleLocal { local, .. }
                | Instruction::InitLocal {
                    module_slot: Some(_),
                    local,
                    ..
                } => {
                    if let Some(slot) = module_bound.get_mut(*local) {
                        *slot = true;
                    }
                }
                Instruction::BorrowTemporary { source, .. } => {
                    temp_sources.push(*source);
                }
                Instruction::IntoIterator { destination, .. } => {
                    if let Some(slot) = iterator_regs.get_mut(*destination) {
                        *slot = true;
                    }
                }
                Instruction::IteratorNext { iterator, .. } => {
                    if let Some(slot) = iterator_regs.get_mut(*iterator) {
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

        let return_layout = layouts.layout_id(&function.return_type).ok_or_else(|| {
            BytecodeError::new(
                format!("missing layout for return type `{}`", function.return_type),
                function.span,
            )
        })?;

        // First pass: resolve layout IDs, drop-bit spans, and borrow-header trees.
        let mut total_drop_bits: u16 = 0;
        let mut borrow_node_specs: Vec<BorrowNodeSpec> = Vec::new();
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
            let storage_kind = if module_bound[local] {
                LocalStorageKind::ModuleSlot
            } else if is_captured[local] {
                LocalStorageKind::Captured
            } else {
                LocalStorageKind::Inline
            };
            let drop_bit_len = match storage_kind {
                LocalStorageKind::ModuleSlot => 0,
                LocalStorageKind::Captured => 1,
                LocalStorageKind::Inline => layout.drop_bits,
            };
            let drop_bit_start = alloc_drop_bits(&mut total_drop_bits, drop_bit_len, function)?;
            let borrow_header_index =
                if storage_kind == LocalStorageKind::Inline && borrowed_locals[local] {
                    alloc_borrow_headers(&mut borrow_node_specs, layout_id, layouts, function)?
                } else {
                    u16::MAX
                };
            local_specs.push((
                layout_id,
                drop_bit_start,
                drop_bit_len,
                borrow_header_index,
                storage_kind,
            ));
        }

        let mut register_specs = Vec::with_capacity(function.register_count);
        for (register, &is_iterator) in iterator_regs.iter().enumerate() {
            let layout_id = if is_iterator {
                layouts.opaque_cursor_layout()
            } else {
                let ty = &function.register_types[register];
                layouts.layout_id(ty).ok_or_else(|| {
                    BytecodeError::new(
                        format!("missing layout for register type `{ty}`"),
                        function.span,
                    )
                })?
            };
            let layout = layouts.get(layout_id);
            let drop_bit_len = layout.drop_bits;
            let drop_bit_start = alloc_drop_bits(&mut total_drop_bits, drop_bit_len, function)?;
            register_specs.push((layout_id, drop_bit_start, drop_bit_len));
        }

        let mut temp_specs = Vec::with_capacity(temp_sources.len());
        for source in temp_sources {
            let (layout_id, _, _) = register_specs[source];
            let layout = layouts.get(layout_id);
            let drop_bit_len = layout.drop_bits;
            let drop_bit_start = alloc_drop_bits(&mut total_drop_bits, drop_bit_len, function)?;
            let borrow_header_index =
                alloc_borrow_headers(&mut borrow_node_specs, layout_id, layouts, function)?;
            temp_specs.push((layout_id, drop_bit_start, drop_bit_len, borrow_header_index));
        }

        let borrow_header_count = u16::try_from(borrow_node_specs.len()).map_err(|_| {
            BytecodeError::new(
                format!(
                    "function `{}` exceeds borrow-header capacity",
                    function.name
                ),
                function.span,
            )
        })?;

        // Second pass: lay out frame regions in order:
        // 1. DropFlagWords ([u64; drop_flag_words]) at offset 0
        // 2. BorrowHeaders ([BorrowHeader; borrow_header_count], 8 B each)
        // 3. Locals (including captures, module slots, and params)
        // 4. Registers / temporaries
        // 5. Anonymous BorrowTemporary storage slots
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
        for (layout_id, drop_bit_start, drop_bit_len, borrow_header_index, storage_kind) in
            local_specs
        {
            let (size, align) = match storage_kind {
                LocalStorageKind::Captured => {
                    (size_of::<usize>() as u32, align_of::<usize>() as u32)
                }
                LocalStorageKind::ModuleSlot => (size_of::<u32>() as u32, align_of::<u32>() as u32),
                LocalStorageKind::Inline => {
                    let layout = layouts.get(layout_id);
                    (layout.size, u32::from(layout.align))
                }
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
                captured: storage_kind == LocalStorageKind::Captured,
                storage_kind,
            });
        }

        let mut register_slots = Vec::with_capacity(function.register_count);
        for (register, (layout_id, drop_bit_start, drop_bit_len)) in
            register_specs.into_iter().enumerate()
        {
            let layout = layouts.get(layout_id);
            let byte_offset = if drop_bit_len == 0 && !used_regs[register] {
                0
            } else {
                let off = align_up(cursor, u32::from(layout.align), function.span)?;
                cursor = off
                    .checked_add(layout.size)
                    .ok_or_else(|| BytecodeError::new("frame size overflow", function.span))?;
                off
            };
            register_slots.push(SlotPlan {
                byte_offset,
                layout_id,
                drop_bit_start,
                drop_bit_len,
                borrow_header_index: u16::MAX,
                captured: false,
                storage_kind: LocalStorageKind::Inline,
            });
        }

        let mut temp_slots = Vec::with_capacity(temp_specs.len());
        for (layout_id, drop_bit_start, drop_bit_len, borrow_header_index) in temp_specs {
            let layout = layouts.get(layout_id);
            let byte_offset = align_up(cursor, u32::from(layout.align), function.span)?;
            cursor = byte_offset
                .checked_add(layout.size)
                .ok_or_else(|| BytecodeError::new("frame size overflow", function.span))?;
            temp_slots.push(SlotPlan {
                byte_offset,
                layout_id,
                drop_bit_start,
                drop_bit_len,
                borrow_header_index,
                captured: false,
                storage_kind: LocalStorageKind::Inline,
            });
        }

        let total_bytes = align_up(cursor, 16, function.span)?;
        let param_slots = (0..function.parameter_count)
            .map(|param| local_slots[function.capture_count + param].byte_offset)
            .collect::<Vec<_>>()
            .into_boxed_slice();

        let reverse_drop_order = build_reverse_drops(&local_slots);
        let reverse_register_drops = build_reverse_drops(&register_slots);
        let reverse_temp_drops = build_reverse_drops(&temp_slots);
        let has_callable_param_checks = function.parameter_capabilities.iter().any(Option::is_some);
        let ret_layout_entry = layouts.get(return_layout);
        let ret_trivial_copy =
            ret_layout_entry.is_bitwise_copy() && !ret_layout_entry.contains_refs();
        let params_trivial_copy = (0..function.parameter_count).all(|param| {
            let slot = local_slots[function.capture_count + param];
            let l = layouts.get(slot.layout_id);
            slot.storage_kind == LocalStorageKind::Inline
                && slot.drop_bit_len == 0
                && l.is_bitwise_copy()
                && !l.contains_refs()
        });
        let is_trivial_copy_frame = function.capture_count == 0
            && drop_flag_words == 0
            && borrow_header_count == 0
            && !has_callable_param_checks
            && ret_trivial_copy
            && params_trivial_copy;
        let only_capture_local_drops = reverse_drop_order
            .iter()
            .all(|d| (d.local as usize) < function.capture_count);
        let is_fast_closure_frame = drop_flag_words <= 1
            && borrow_header_count == 0
            && !has_callable_param_checks
            && reverse_register_drops.is_empty()
            && reverse_temp_drops.is_empty()
            && only_capture_local_drops
            && ret_trivial_copy
            && params_trivial_copy;

        let is_vm_ref_drop = |entry: &DropLocalEntry| {
            !entry.captured
                && entry.drop_bit_len == 1
                && matches!(
                    layouts.get(entry.layout_id).kind,
                    VmLayoutKind::VmRef { .. }
                )
        };
        let params_copy_or_vm_ref = (0..function.parameter_count).all(|param| {
            let slot = local_slots[function.capture_count + param];
            let l = layouts.get(slot.layout_id);
            slot.storage_kind == LocalStorageKind::Inline
                && ((slot.drop_bit_len == 0 && l.is_bitwise_copy() && !l.contains_refs())
                    || (slot.drop_bit_len == 1 && matches!(l.kind, VmLayoutKind::VmRef { .. })))
        });
        let is_fast_ref_frame = function.capture_count == 0
            && drop_flag_words == 1
            && borrow_header_count == 0
            && !has_callable_param_checks
            && reverse_temp_drops.is_empty()
            && ret_trivial_copy
            && params_copy_or_vm_ref
            && reverse_drop_order.iter().all(is_vm_ref_drop)
            && reverse_register_drops.iter().all(is_vm_ref_drop);

        let mut fast_entry_drop_mask = 0u64;
        let mut fast_drop_offsets = Vec::new();
        if is_fast_closure_frame && !is_trivial_copy_frame {
            for slot in local_slots.iter().take(function.capture_count) {
                if slot.drop_bit_len == 1 {
                    fast_entry_drop_mask |= 1u64 << slot.drop_bit_start;
                }
            }
            for d in &reverse_drop_order {
                fast_drop_offsets.push((d.byte_offset, d.drop_bit_start));
            }
        } else if is_fast_ref_frame {
            for slot in local_slots.iter().take(function.parameter_count) {
                if slot.drop_bit_len == 1 {
                    fast_entry_drop_mask |= 1u64 << slot.drop_bit_start;
                }
            }
            // Drop registers first, then locals in reverse order (matching `pop_and_drop_frame`).
            for d in &reverse_register_drops {
                fast_drop_offsets.push((d.byte_offset, d.drop_bit_start));
            }
            for d in &reverse_drop_order {
                fast_drop_offsets.push((d.byte_offset, d.drop_bit_start));
            }
        }

        Ok(Self {
            total_bytes,
            drop_flag_words,
            borrow_header_count,
            drop_flags_offset,
            borrow_headers_offset,
            borrow_node_specs: borrow_node_specs.into_boxed_slice(),
            local_slots: local_slots.into_boxed_slice(),
            register_slots: register_slots.into_boxed_slice(),
            temp_slots: temp_slots.into_boxed_slice(),
            param_slots,
            reverse_drop_order,
            reverse_register_drops,
            reverse_temp_drops,
            return_layout,
            local_mutability: function.local_mutability.clone().into_boxed_slice(),
            capture_count: function.capture_count,
            parameter_count: function.parameter_count,
            is_trivial_copy_frame,
            is_fast_closure_frame,
            is_fast_ref_frame,
            fast_entry_drop_mask,
            fast_drop_offsets: fast_drop_offsets.into_boxed_slice(),
            has_callable_param_checks,
        })
    }
}

fn build_reverse_drops(slots: &[SlotPlan]) -> Box<[DropLocalEntry]> {
    slots
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, slot)| slot.drop_bit_len > 0)
        .map(|(index, slot)| DropLocalEntry {
            local: index as u32,
            byte_offset: slot.byte_offset,
            layout_id: slot.layout_id,
            drop_bit_start: slot.drop_bit_start,
            drop_bit_len: slot.drop_bit_len,
            captured: slot.captured,
        })
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

fn alloc_drop_bits(
    total_drop_bits: &mut u16,
    drop_bit_len: u16,
    function: &BytecodeFunction,
) -> Result<u16, BytecodeError> {
    if drop_bit_len == 0 {
        return Ok(0);
    }
    let start = *total_drop_bits;
    *total_drop_bits = total_drop_bits.checked_add(drop_bit_len).ok_or_else(|| {
        BytecodeError::new(
            format!(
                "function `{}` exceeds drop-flag bit capacity",
                function.name
            ),
            function.span,
        )
    })?;
    Ok(start)
}

fn alloc_borrow_headers(
    specs: &mut Vec<BorrowNodeSpec>,
    layout_id: LayoutId,
    layouts: &LayoutTable,
    function: &BytecodeFunction,
) -> Result<u16, BytecodeError> {
    let start = u16::try_from(specs.len()).map_err(|_| {
        BytecodeError::new(
            format!(
                "function `{}` exceeds borrow-header capacity",
                function.name
            ),
            function.span,
        )
    })?;
    let expected_end = specs
        .len()
        .checked_add(usize::from(layouts.get(layout_id).borrow_nodes))
        .ok_or_else(|| {
            BytecodeError::new(
                format!(
                    "function `{}` exceeds borrow-header capacity",
                    function.name
                ),
                function.span,
            )
        })?;
    if expected_end >= usize::from(u16::MAX) {
        return Err(BytecodeError::new(
            format!(
                "function `{}` exceeds borrow-header capacity",
                function.name
            ),
            function.span,
        ));
    }
    layouts.populate_borrow_node_specs(layout_id, specs);
    Ok(start)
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
