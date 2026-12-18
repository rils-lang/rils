//! Direct linear-frame execution of local and reference `VmOp`s.

use std::{
    cell::Cell,
    ptr::{self, NonNull},
    rc::Rc,
};

use rils_native::LayoutId;

use super::*;
use crate::image::{
    FramePlan, LocalStorageKind, VmLayoutKind,
    borrow::{
        BorrowHeader, CaptureCell, DynamicRefGuard, HeapTempGuard, ModuleSlot, ModuleSlotOrigin,
        VmRef, VmRefKind, VmSliceRef, VmStrRef,
    },
    bridge::{self, SlotReadMode},
    containers::{ContainerBorrowLease, RawCollectionData, VmCollection, VmCollectionKind},
    raw_ops,
    vm_op::SlotRef,
};

pub(super) struct ResolvedLocal {
    pub(super) ptr: *mut u8,
    pub(super) layout_id: LayoutId,
    pub(super) flags: *mut u64,
    pub(super) bit_start: u16,
    pub(super) header: Option<*const BorrowHeader>,
    pub(super) mutable: bool,
    pub(super) depth: u16,
    pub(super) origin: ModuleSlotOrigin,
    /// `Some` for heap cells (`CaptureCell` / `ModuleSlot`) whose `initialized` flag tracks
    /// initialization separately for zero-drop-bit Copy types.
    pub(super) init_cell: Option<*const Cell<bool>>,
    /// Keeps `ModuleSlot` alive for the duration of the operation (`CaptureCell` is already kept
    /// alive by the active stack frame's owned `Rc<CaptureCell>` slot).
    pub(super) _keep_module: Option<Rc<ModuleSlot>>,
}

impl VirtualMachine<'_> {
    pub(super) fn resolve_local(
        &self,
        base: *mut u8,
        plan: &FramePlan,
        local: usize,
        span: Span,
    ) -> Result<ResolvedLocal, BytecodeError> {
        let slot = plan.local_slots[local];
        let frame_depth = self.frame().depth;
        match slot.storage_kind {
            LocalStorageKind::Inline => {
                let header = if slot.borrow_header_index != u16::MAX {
                    Some(unsafe {
                        base.add(plan.borrow_headers_offset as usize)
                            .cast::<BorrowHeader>()
                            .add(slot.borrow_header_index as usize)
                            as *const BorrowHeader
                    })
                } else {
                    None
                };
                Ok(ResolvedLocal {
                    ptr: unsafe { base.add(slot.byte_offset as usize) },
                    layout_id: slot.layout_id,
                    flags: base.cast::<u64>(),
                    bit_start: slot.drop_bit_start,
                    header,
                    mutable: plan.local_mutability[local],
                    depth: frame_depth,
                    origin: ModuleSlotOrigin::Local,
                    init_cell: None,
                    _keep_module: None,
                })
            }
            LocalStorageKind::Captured => {
                if !unsafe { raw_ops::bit_get(base.cast::<u64>(), slot.drop_bit_start) } {
                    return Err(BytecodeError::new(
                        "use of moved or uninitialized local",
                        span,
                    ));
                }
                // SAFETY: the active frame owns this `Rc<CaptureCell>` for the duration of the op.
                let cell: &CaptureCell = unsafe {
                    &*base
                        .add(slot.byte_offset as usize)
                        .cast::<Rc<CaptureCell>>()
                };
                let ptr = cell.data_ptr();
                let flags = cell.drop_flags_ptr();
                let header = Some(cell.header_ptr());
                let mutable = cell.mutable;
                let init_cell = Some(&cell.initialized as *const Cell<bool>);
                Ok(ResolvedLocal {
                    ptr,
                    layout_id: cell.layout_id,
                    flags,
                    bit_start: 0,
                    header,
                    mutable,
                    // Heap CaptureCells must never receive stack-local references.
                    depth: 0,
                    origin: ModuleSlotOrigin::Local,
                    init_cell,
                    _keep_module: None,
                })
            }
            LocalStorageKind::ModuleSlot => {
                let slot_idx =
                    unsafe { ptr::read(base.add(slot.byte_offset as usize).cast::<u32>()) }
                        as usize;
                let ms = self
                    .state
                    .module_slots
                    .as_ref()
                    .and_then(|table| table.borrow().get(slot_idx).cloned().flatten())
                    .ok_or_else(|| {
                        BytecodeError::new("module binding accessed before initialization", span)
                    })?;
                let ptr = ms.data.as_ptr();
                let flags = ms.drop_flags_ptr();
                let header = Some(ms.header_ptr());
                let mutable = ms.mutable;
                let origin = ms.origin;
                let init_cell = Some(&ms.initialized as *const Cell<bool>);
                Ok(ResolvedLocal {
                    ptr,
                    layout_id: ms.layout_id,
                    flags,
                    bit_start: 0,
                    header,
                    mutable,
                    // Static/module slots may only retain static-depth references.
                    depth: 0,
                    origin,
                    init_cell,
                    _keep_module: Some(ms),
                })
            }
        }
    }

    pub(super) fn check_local_initialized(
        &self,
        resolved: &ResolvedLocal,
        span: Span,
    ) -> Result<(), BytecodeError> {
        if let Some(cell) = resolved.init_cell
            && !unsafe { (*cell).get() }
        {
            return Err(BytecodeError::new(
                "use of moved or uninitialized local",
                span,
            ));
        }
        let drop_bits = self.layouts().get(resolved.layout_id).drop_bits;
        if drop_bits > 0
            && !unsafe { raw_ops::bits_all_set(resolved.flags, resolved.bit_start, drop_bits) }
        {
            let msg = if unsafe {
                raw_ops::bits_any_set(resolved.flags, resolved.bit_start, drop_bits)
            } {
                "use of partially moved local"
            } else {
                "use of moved or uninitialized local"
            };
            return Err(BytecodeError::new(msg, span));
        }
        Ok(())
    }

    pub(super) fn exec_init_local(
        &mut self,
        base: *mut u8,
        plan: &FramePlan,
        local: u32,
        src: SlotRef,
        module_slot: u32,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let local_idx = local as usize;
        let slot = plan.local_slots[local_idx];
        let layouts = self.layouts();
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        let frame_depth = self.frame().depth;
        let flags = base.cast::<u64>();

        match slot.storage_kind {
            LocalStorageKind::Inline => {
                if slot.borrow_header_index != u16::MAX {
                    let header = unsafe {
                        base.add(plan.borrow_headers_offset as usize)
                            .cast::<BorrowHeader>()
                            .add(slot.borrow_header_index as usize)
                    };
                    if !unsafe { BorrowHeader::can_overwrite(header) } {
                        return Err(BytecodeError::new(
                            "cannot replace a value while part of it is referenced",
                            span,
                        ));
                    }
                }
                let dst_ptr = unsafe { base.add(slot.byte_offset as usize) };
                if slot.drop_bit_len > 0
                    && unsafe {
                        raw_ops::bits_any_set(flags, slot.drop_bit_start, slot.drop_bit_len)
                    }
                {
                    let check_dyn = !matches!(
                        layouts.get(slot.layout_id).kind,
                        VmLayoutKind::Unit
                            | VmLayoutKind::Bool
                            | VmLayoutKind::Char
                            | VmLayoutKind::Integer(_)
                            | VmLayoutKind::Float(_)
                            | VmLayoutKind::String
                            | VmLayoutKind::StrRef
                            | VmLayoutKind::VmRef { .. }
                            | VmLayoutKind::SliceRef { .. }
                            | VmLayoutKind::VmCursor { .. }
                            | VmLayoutKind::Callable
                    );
                    if check_dyn
                        && unsafe {
                            raw_ops::has_active_dynamic_borrows(dst_ptr, slot.layout_id, layouts)
                        }
                    {
                        return Err(BytecodeError::new(
                            "cannot replace a value while part of it is referenced",
                            span,
                        ));
                    }
                    unsafe {
                        raw_ops::drop_in_place(
                            dst_ptr,
                            slot.layout_id,
                            flags,
                            slot.drop_bit_start,
                            layouts,
                        );
                    }
                }
                unsafe {
                    self.move_reg_into(base, src, dst_ptr);
                    if slot.drop_bit_len > 0 {
                        raw_ops::bits_set_range(flags, slot.drop_bit_start, slot.drop_bit_len);
                    }
                }
                Ok(())
            }
            LocalStorageKind::Captured => {
                // References to stack locals may not be captured into heap CaptureCells.
                unsafe {
                    raw_ops::check_no_ref_escape(src_ptr, src.layout_id, 0, layouts)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                }
                let cell = CaptureCell::new_uninitialized(
                    slot.layout_id,
                    Rc::clone(&self.linked.layout_table),
                    plan.local_mutability[local_idx],
                    frame_depth,
                    span,
                )?;
                let layout = layouts.get(slot.layout_id);
                unsafe {
                    self.move_reg_into(base, src, cell.data_ptr());
                    if layout.drop_bits > 0 {
                        raw_ops::bits_set_range(cell.drop_flags_ptr(), 0, layout.drop_bits);
                    }
                    cell.initialized.set(true);
                }
                let cell_slot_ptr = unsafe {
                    base.add(slot.byte_offset as usize)
                        .cast::<Rc<CaptureCell>>()
                };
                if unsafe { raw_ops::bit_get(flags, slot.drop_bit_start) } {
                    unsafe {
                        raw_ops::bit_clear(flags, slot.drop_bit_start);
                        ptr::drop_in_place(cell_slot_ptr);
                    }
                }
                unsafe {
                    ptr::write(cell_slot_ptr, cell);
                    raw_ops::bit_set(flags, slot.drop_bit_start);
                }
                Ok(())
            }
            LocalStorageKind::ModuleSlot => {
                if module_slot == u32::MAX {
                    return Err(BytecodeError::new(
                        "missing module slot index for module local initialization",
                        span,
                    ));
                }
                unsafe {
                    raw_ops::check_no_ref_escape(src_ptr, src.layout_id, 0, layouts)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                }
                let ms = ModuleSlot::new_uninitialized(
                    slot.layout_id,
                    Rc::clone(&self.linked.layout_table),
                    plan.local_mutability[local_idx],
                    ModuleSlotOrigin::Local,
                    span,
                )?;
                let drop_bits = self.linked.layout_table.get(slot.layout_id).drop_bits;
                let idx = module_slot as usize;
                let already_init = self
                    .state
                    .module_slots
                    .as_ref()
                    .is_some_and(|table| table.borrow().get(idx).is_some_and(Option::is_some));
                if already_init {
                    return Err(BytecodeError::new(
                        "module binding already initialized",
                        span,
                    ));
                }
                unsafe {
                    self.move_reg_into(base, src, ms.data.as_ptr());
                    if drop_bits > 0 {
                        raw_ops::bits_set_range(ms.drop_flags_ptr(), 0, drop_bits);
                    }
                    ms.initialized.set(true);
                }
                let table = self
                    .state
                    .module_slots
                    .get_or_insert_with(|| Rc::new(RefCell::new(Vec::new())));
                let mut borrow = table.borrow_mut();
                if idx >= borrow.len() {
                    borrow.resize_with(idx + 1, || None);
                }
                borrow[idx] = Some(ms);
                drop(borrow);
                unsafe {
                    ptr::write(
                        base.add(slot.byte_offset as usize).cast::<u32>(),
                        module_slot,
                    );
                }
                Ok(())
            }
        }
    }

    pub(super) fn exec_bind_module_local(
        &self,
        base: *mut u8,
        plan: &FramePlan,
        local: u32,
        slot: u32,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let exists = self
            .state
            .module_slots
            .as_ref()
            .and_then(|table| {
                table
                    .borrow()
                    .get(slot as usize)
                    .and_then(Option::as_ref)
                    .map(|_| ())
            })
            .is_some();
        if !exists {
            return Err(BytecodeError::new(
                "module binding accessed before initialization",
                span,
            ));
        }
        let local_plan = plan.local_slots[local as usize];
        unsafe {
            ptr::write(
                base.add(local_plan.byte_offset as usize).cast::<u32>(),
                slot,
            );
        }
        Ok(())
    }

    pub(super) fn exec_store_local(
        &self,
        base: *mut u8,
        plan: &FramePlan,
        local: u32,
        src: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let resolved = self.resolve_local(base, plan, local as usize, span)?;
        if !resolved.mutable {
            return Err(BytecodeError::new("cannot assign to immutable local", span));
        }
        if let Some(header) = resolved.header
            && !unsafe { BorrowHeader::can_overwrite(header) }
        {
            return Err(BytecodeError::new(
                "cannot replace a value while part of it is referenced",
                span,
            ));
        }
        let layouts = self.layouts();
        let dst_layout = layouts.get(resolved.layout_id);
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        unsafe {
            raw_ops::check_no_ref_escape(src_ptr, src.layout_id, resolved.depth, layouts)
                .map_err(|msg| BytecodeError::new(msg, span))?;
        }
        if dst_layout.drop_bits > 0
            && unsafe {
                raw_ops::bits_any_set(resolved.flags, resolved.bit_start, dst_layout.drop_bits)
            }
        {
            if unsafe {
                raw_ops::has_active_dynamic_borrows(resolved.ptr, resolved.layout_id, layouts)
            } {
                return Err(BytecodeError::new(
                    "cannot replace a value while part of it is referenced",
                    span,
                ));
            }
            unsafe {
                raw_ops::drop_in_place(
                    resolved.ptr,
                    resolved.layout_id,
                    resolved.flags,
                    resolved.bit_start,
                    layouts,
                );
            }
        }
        unsafe {
            self.move_reg_into(base, src, resolved.ptr);
            if dst_layout.drop_bits > 0 {
                raw_ops::bits_set_range(resolved.flags, resolved.bit_start, dst_layout.drop_bits);
            }
            if let Some(cell) = resolved.init_cell {
                (*cell).set(true);
            }
        }
        Ok(())
    }

    pub(super) fn exec_take_local(
        &self,
        base: *mut u8,
        plan: &FramePlan,
        dst: SlotRef,
        local: u32,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let resolved = self.resolve_local(base, plan, local as usize, span)?;
        self.check_local_initialized(&resolved, span)?;
        let layouts = self.layouts();
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };

        if resolved.origin == ModuleSlotOrigin::Constant {
            unsafe {
                raw_ops::clone_constant_in_place(resolved.ptr, dst_ptr, dst.layout_id, layouts)
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                self.mark_slot_init(base, dst);
            }
            return Ok(());
        }

        if unsafe { raw_ops::is_runtime_copy(resolved.ptr, resolved.layout_id, layouts) } {
            unsafe {
                raw_ops::copy_in_place(resolved.ptr, dst_ptr, dst.layout_id, layouts)
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                self.mark_slot_init(base, dst);
            }
            return Ok(());
        }

        // Move non-Copy local.
        if resolved.origin == ModuleSlotOrigin::Static {
            return Err(BytecodeError::new(
                "cannot move a non-Copy value out of a static",
                span,
            ));
        }
        if let Some(header) = resolved.header
            && !unsafe { BorrowHeader::can_move(header) }
        {
            return Err(BytecodeError::new(
                "cannot move local while it is referenced",
                span,
            ));
        }
        if unsafe { raw_ops::has_active_dynamic_borrows(resolved.ptr, resolved.layout_id, layouts) }
        {
            return Err(BytecodeError::new(
                "cannot move local while it is referenced",
                span,
            ));
        }

        let src_layout = layouts.get(resolved.layout_id);
        unsafe {
            if src_layout.drop_bits > 0 {
                raw_ops::bits_clear_range(resolved.flags, resolved.bit_start, src_layout.drop_bits);
            }
            if let Some(cell) = resolved.init_cell {
                (*cell).set(false);
            }
            if src_layout.size > 0 {
                ptr::copy_nonoverlapping(resolved.ptr, dst_ptr, src_layout.size as usize);
            }
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_drop_local(&self, base: *mut u8, plan: &FramePlan, local: u32) {
        let slot = plan.local_slots[local as usize];
        let flags = base.cast::<u64>();
        match slot.storage_kind {
            LocalStorageKind::Inline => {
                if slot.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::drop_in_place(
                            base.add(slot.byte_offset as usize),
                            slot.layout_id,
                            flags,
                            slot.drop_bit_start,
                            self.layouts(),
                        );
                    }
                }
            }
            LocalStorageKind::Captured => {
                if unsafe { raw_ops::bit_get(flags, slot.drop_bit_start) } {
                    unsafe {
                        raw_ops::bit_clear(flags, slot.drop_bit_start);
                        ptr::drop_in_place(
                            base.add(slot.byte_offset as usize)
                                .cast::<Rc<CaptureCell>>(),
                        );
                    }
                }
            }
            LocalStorageKind::ModuleSlot => {}
        }
    }

    #[inline]
    pub(in crate::image) fn exec_drop_register(&self, base: *mut u8, reg: SlotRef) {
        if reg.drop_bit_len > 0 {
            unsafe {
                raw_ops::drop_in_place(
                    base.add(reg.byte_offset as usize),
                    reg.layout_id,
                    base.cast::<u64>(),
                    reg.drop_bit_start,
                    self.layouts(),
                );
            }
        }
    }

    pub(super) fn exec_borrow_local(
        &self,
        base: *mut u8,
        plan: &FramePlan,
        dst: SlotRef,
        local: u32,
        mutable: bool,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let resolved = self.resolve_local(base, plan, local as usize, span)?;
        self.check_local_initialized(&resolved, span)?;
        if mutable && !resolved.mutable {
            return Err(BytecodeError::new(
                "cannot mutably borrow immutable local",
                span,
            ));
        }
        let header = resolved.header.ok_or_else(|| {
            BytecodeError::new("borrowed local is missing a BorrowHeader slot", span)
        })?;
        let target = NonNull::new(resolved.ptr)
            .ok_or_else(|| BytecodeError::new("null local borrow target", span))?;
        let vm_ref = unsafe {
            VmRef::new_stack(target, header, mutable)
                .map_err(|msg| BytecodeError::new(msg, span))?
        };
        unsafe {
            ptr::write(base.add(dst.byte_offset as usize).cast::<VmRef>(), vm_ref);
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_borrow_temp(
        &self,
        base: *mut u8,
        plan: &FramePlan,
        dst: SlotRef,
        src: SlotRef,
        temp_slot: u32,
        mutable: bool,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let temp = plan.temp_slots[temp_slot as usize];
        let header = unsafe {
            base.add(plan.borrow_headers_offset as usize)
                .cast::<BorrowHeader>()
                .add(temp.borrow_header_index as usize)
        };
        let header_ref = unsafe { &*header };
        let vm_ref = if temp.drop_bit_len == 0
            && header_ref.self_count() == 0
            && header_ref.child_count() == 0
        {
            // Fast path: Copy/trivial anonymous temp slot on linear stack (0 heap allocations).
            let temp_ptr = unsafe { base.add(temp.byte_offset as usize) };
            let flags = base.cast::<u64>();
            if temp.drop_bit_len > 0 {
                unsafe {
                    raw_ops::drop_in_place(
                        temp_ptr,
                        temp.layout_id,
                        flags,
                        temp.drop_bit_start,
                        self.layouts(),
                    );
                }
            }
            unsafe {
                self.move_reg_into(base, src, temp_ptr);
                if temp.drop_bit_len > 0 {
                    raw_ops::bits_set_range(flags, temp.drop_bit_start, temp.drop_bit_len);
                }
                VmRef::new_stack(NonNull::new_unchecked(temp_ptr), header, mutable)
                    .map_err(|msg| BytecodeError::new(msg, span))?
            }
        } else {
            // Rare fallback: an earlier loop iteration's borrow of this temp slot is still live.
            let src_ptr = unsafe { base.add(src.byte_offset as usize) };
            let guard = unsafe {
                HeapTempGuard::from_moved(
                    src_ptr,
                    src.layout_id,
                    Rc::clone(&self.linked.layout_table),
                    self.frame().depth,
                    span,
                )?
            };
            if src.drop_bit_len > 0 {
                unsafe {
                    raw_ops::bits_clear_range(
                        base.cast::<u64>(),
                        src.drop_bit_start,
                        src.drop_bit_len,
                    );
                }
            }
            let target = guard.data;
            VmRef::new_heap_temp(target, guard, mutable)
        };
        unsafe {
            ptr::write(base.add(dst.byte_offset as usize).cast::<VmRef>(), vm_ref);
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_reborrow(
        &self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        mutable: bool,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match &self.layouts().get(src.layout_id).kind {
            VmLayoutKind::StrRef => {
                if mutable {
                    return Err(BytecodeError::new(
                        "cannot mutably borrow through an immutable reference",
                        span,
                    ));
                }
                let str_ref = unsafe { ptr::read(src_ptr.cast::<VmStrRef>()) };
                let cloned = unsafe {
                    str_ref
                        .clone_ref()
                        .map_err(|msg| BytecodeError::new(msg, span))?
                };
                self.exec_drop_register(base, src);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmStrRef>(), cloned);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            VmLayoutKind::SliceRef { .. } => {
                let slice_ref = unsafe { ptr::read(src_ptr.cast::<VmSliceRef>()) };
                let reborrowed = unsafe {
                    slice_ref
                        .reborrow(mutable)
                        .map_err(|msg| BytecodeError::new(msg, span))?
                };
                self.exec_drop_register(base, src);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmSliceRef>(), reborrowed);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            VmLayoutKind::VmRef { inner, .. }
                if matches!(
                    self.layouts().get(dst.layout_id).kind,
                    VmLayoutKind::SliceRef { .. }
                ) =>
            {
                let _ = inner;
                let outer = unsafe { ptr::read(src_ptr.cast::<VmRef>()) };
                let reborrowed = if let Some(guard) = unsafe { outer.dynamic_guard() } {
                    let nested = guard
                        .reference
                        .projection_next()
                        .map_err(|msg| BytecodeError::new(msg, span))?
                        .ok_or_else(|| {
                            BytecodeError::new("cannot reborrow a non-reference value", span)
                        })?;
                    if mutable && !nested.mutable {
                        self.exec_drop_register(base, src);
                        return Err(BytecodeError::new(
                            "cannot mutably borrow through an immutable reference",
                            span,
                        ));
                    }
                    let effective = if nested.mutable != mutable {
                        Rc::new(
                            nested
                                .reborrow(mutable)
                                .map_err(|msg| BytecodeError::new(msg, span))?,
                        )
                    } else {
                        nested
                    };
                    let len = effective
                        .with_borrowed_target(|read| match read {
                            rils_execution::value::borrowed::Read::View(view) => view
                                .sequence_len()
                                .ok()
                                .or_else(|| view.layout().ok().and_then(|l| l.field_count()))
                                .unwrap_or(0),
                            _ => 0,
                        })
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                    let next_guard = unsafe {
                        DynamicRefGuard::new(effective, guard.root_depth, guard.root_header)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    };
                    VmSliceRef::new_dynamic(len, next_guard, mutable)
                } else {
                    let inner_slice =
                        unsafe { ptr::read(outer.target.as_ptr().cast::<VmSliceRef>()) };
                    unsafe {
                        inner_slice
                            .reborrow(mutable)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    }
                };
                self.exec_drop_register(base, src);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmSliceRef>(), reborrowed);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            VmLayoutKind::VmRef { inner, .. }
                if matches!(self.layouts().get(*inner).kind, VmLayoutKind::VmRef { .. })
                    && !matches!(
                        self.layouts().get(dst.layout_id).kind,
                        VmLayoutKind::VmRef { inner: dst_inner, .. } if dst_inner == *inner
                    ) =>
            {
                let outer = unsafe { ptr::read(src_ptr.cast::<VmRef>()) };
                let next = if let Some(guard) = unsafe { outer.dynamic_guard() } {
                    let nested = guard
                        .reference
                        .projection_next()
                        .map_err(|msg| BytecodeError::new(msg, span))?
                        .ok_or_else(|| {
                            BytecodeError::new("cannot reborrow a non-reference value", span)
                        })?;
                    if mutable && !nested.mutable {
                        self.exec_drop_register(base, src);
                        return Err(BytecodeError::new(
                            "cannot mutably borrow through an immutable reference",
                            span,
                        ));
                    }
                    let effective = if nested.mutable != mutable {
                        Rc::new(
                            nested
                                .reborrow(mutable)
                                .map_err(|msg| BytecodeError::new(msg, span))?,
                        )
                    } else {
                        nested
                    };
                    let next_guard = unsafe {
                        DynamicRefGuard::new(effective, guard.root_depth, guard.root_header)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    };
                    VmRef::new_dynamic(next_guard, mutable)
                } else {
                    let inner_ref = unsafe { ptr::read(outer.target.as_ptr().cast::<VmRef>()) };
                    unsafe {
                        inner_ref
                            .reborrow(mutable)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    }
                };
                self.exec_drop_register(base, src);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmRef>(), next);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            _ => {
                let vm_ref = unsafe { ptr::read(src_ptr.cast::<VmRef>()) };
                let next = unsafe {
                    vm_ref
                        .reborrow(mutable)
                        .map_err(|msg| BytecodeError::new(msg, span))?
                };
                self.exec_drop_register(base, src);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmRef>(), next);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
        }
    }

    pub(super) fn exec_coerce_str(
        &self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        let vm_ref = unsafe { ptr::read(src_ptr.cast::<VmRef>()) };
        let str_ref = match vm_ref.kind() {
            VmRefKind::Dynamic(guard_ptr) => {
                let guard = unsafe { &*guard_ptr };
                let len = guard
                    .reference
                    .with_str(str::len)
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let sliced = Rc::new(
                    guard
                        .reference
                        .slice_str(0, len)
                        .map_err(|msg| BytecodeError::new(msg, span))?,
                );
                let (raw_ptr, slen) = sliced
                    .with_str(|s| (s.as_ptr(), s.len()))
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let next_guard = unsafe {
                    DynamicRefGuard::new(sliced, guard.root_depth, guard.root_header)
                        .map_err(|msg| BytecodeError::new(msg, span))?
                };
                self.exec_drop_register(base, src);
                let text = if slen == 0 {
                    ""
                } else {
                    unsafe {
                        std::str::from_utf8_unchecked(std::slice::from_raw_parts(raw_ptr, slen))
                    }
                };
                VmStrRef::new_dynamic(text, next_guard)
            }
            VmRefKind::Static
            | VmRefKind::Stack(_)
            | VmRefKind::HeapTemp(_)
            | VmRefKind::Container(_) => {
                let layouts = self.layouts();
                let target_is_opaque = matches!(
                    layouts.get(src.layout_id).kind,
                    VmLayoutKind::VmRef { inner, .. }
                        if matches!(
                            layouts.get(inner).kind,
                            VmLayoutKind::RustLeaf | VmLayoutKind::Opaque
                        )
                );
                let text: &str = if target_is_opaque {
                    let value = unsafe { &*vm_ref.target.as_ptr().cast::<Value>() };
                    let (raw_ptr, len) = match value {
                        Value::Native(object) => object
                            .with::<rils_stdlib::stdlib::path::PathBuf, _>(|path| {
                                let text = path.as_str_raw();
                                (text.as_ptr(), text.len())
                            })
                            .map_err(|msg| BytecodeError::new(msg, span))?,
                        Value::Dynamic(object) => object
                            .with(|dyn_val| {
                                dyn_val
                                    .view()
                                    .with_rust::<rils_stdlib::stdlib::path::PathBuf, _>(|path| {
                                        let text = path.as_str_raw();
                                        (text.as_ptr(), text.len())
                                    })
                            })
                            .map_err(|msg| BytecodeError::new(msg, span))?
                            .map_err(|msg| BytecodeError::new(msg, span))?,
                        _ => {
                            return Err(BytecodeError::new(
                                format!(
                                    "expected string or PathBuf reference, found {}",
                                    value.type_name()
                                ),
                                span,
                            ));
                        }
                    };
                    if len == 0 {
                        ""
                    } else {
                        unsafe {
                            std::str::from_utf8_unchecked(std::slice::from_raw_parts(raw_ptr, len))
                        }
                    }
                } else {
                    let s = unsafe { &*vm_ref.target.as_ptr().cast::<VmString>() };
                    s.as_str()
                };
                let out = unsafe { VmStrRef::from_vm_ref(text, vm_ref) }
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                // Ownership of `vm_ref`'s lease has been transferred into `VmStrRef`.
                if src.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            src.drop_bit_start,
                            src.drop_bit_len,
                        );
                    }
                }
                out
            }
        };
        unsafe {
            ptr::write(dst_ptr.cast::<VmStrRef>(), str_ref);
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_coerce_slice(
        &self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        mutable: bool,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        let vm_ref = unsafe { ptr::read(src_ptr.cast::<VmRef>()) };
        if mutable && !vm_ref.is_mutable() {
            return Err(BytecodeError::new(
                "cannot mutably borrow through an immutable reference",
                span,
            ));
        }
        let VmLayoutKind::VmRef {
            inner: src_inner, ..
        } = layouts.get(src.layout_id).kind
        else {
            return Err(BytecodeError::new(
                "slice coercion requires reference source",
                span,
            ));
        };
        let eff_mut = mutable && vm_ref.is_mutable();
        let slice_ref = match &layouts.get(src_inner).kind {
            VmLayoutKind::Array { length, .. } => {
                let len = *length;
                match vm_ref.kind() {
                    VmRefKind::Dynamic(guard_ptr) => {
                        let guard = unsafe { &*guard_ptr };
                        let reference = if guard.reference.mutable != eff_mut {
                            Rc::new(
                                guard
                                    .reference
                                    .reborrow(eff_mut)
                                    .map_err(|msg| BytecodeError::new(msg, span))?,
                            )
                        } else {
                            Rc::clone(&guard.reference)
                        };
                        let next_guard = unsafe {
                            DynamicRefGuard::new(reference, guard.root_depth, guard.root_header)
                                .map_err(|msg| BytecodeError::new(msg, span))?
                        };
                        self.exec_drop_register(base, src);
                        VmSliceRef::new_dynamic(len, next_guard, eff_mut)
                    }
                    VmRefKind::Static
                    | VmRefKind::Stack(_)
                    | VmRefKind::HeapTemp(_)
                    | VmRefKind::Container(_) => {
                        if src.drop_bit_len > 0 {
                            unsafe {
                                raw_ops::bits_clear_range(
                                    base.cast::<u64>(),
                                    src.drop_bit_start,
                                    src.drop_bit_len,
                                );
                            }
                        }
                        VmSliceRef::from_raw_and_guard(
                            vm_ref.target,
                            len,
                            vm_ref.guard_tagged,
                            eff_mut,
                        )
                    }
                }
            }
            VmLayoutKind::VmCollection {
                kind: VmCollectionKind::Vec,
                ..
            } => match vm_ref.kind() {
                VmRefKind::Dynamic(guard_ptr) => {
                    let guard = unsafe { &*guard_ptr };
                    let len = guard
                        .reference
                        .with_borrowed_target(|read| match read {
                            rils_execution::value::borrowed::Read::View(view) => view
                                .sequence_len()
                                .ok()
                                .or_else(|| view.layout().ok().and_then(|l| l.field_count()))
                                .unwrap_or(0),
                            _ => 0,
                        })
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                    let reference = if guard.reference.mutable != eff_mut {
                        Rc::new(
                            guard
                                .reference
                                .reborrow(eff_mut)
                                .map_err(|msg| BytecodeError::new(msg, span))?,
                        )
                    } else {
                        Rc::clone(&guard.reference)
                    };
                    let next_guard = unsafe {
                        DynamicRefGuard::new(reference, guard.root_depth, guard.root_header)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    };
                    self.exec_drop_register(base, src);
                    VmSliceRef::new_dynamic(len, next_guard, eff_mut)
                }
                _ => {
                    let col = unsafe { &*vm_ref.target.as_ptr().cast::<VmCollection>() };
                    let cell = col.cell();
                    let (data_ptr, len) = {
                        let RawCollectionData::Vec(buf) = (unsafe { &*cell.data.get() }) else {
                            unreachable!("Vec layout always stores RawCollectionData::Vec")
                        };
                        let len = buf.len();
                        let ptr = if len == 0 {
                            NonNull::dangling()
                        } else {
                            unsafe { NonNull::new_unchecked(buf.elem_ptr(0)) }
                        };
                        (ptr, len)
                    };
                    let root_depth = unsafe { vm_ref.frame_depth() };
                    let root_header = match vm_ref.kind() {
                        VmRefKind::Stack(h) => Some(h),
                        _ => None,
                    };
                    let parent = match vm_ref.kind() {
                        VmRefKind::Container(p) => Some(unsafe {
                            Rc::increment_strong_count(p);
                            Rc::from_raw(p)
                        }),
                        _ => None,
                    };
                    let lease = unsafe {
                        ContainerBorrowLease::new_nested(
                            Rc::clone(cell),
                            false,
                            root_depth,
                            root_header,
                            parent,
                        )
                        .map_err(|msg| BytecodeError::new(msg, span))?
                    };
                    self.exec_drop_register(base, src);
                    VmSliceRef::new_container(data_ptr, len, lease, eff_mut)
                }
            },
            _ => {
                return Err(BytecodeError::new(
                    "unsupported source layout for slice coercion",
                    span,
                ));
            }
        };
        unsafe {
            ptr::write(dst_ptr.cast::<VmSliceRef>(), slice_ref);
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_follow_ref(
        &self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let outer = unsafe { ptr::read(base.add(src.byte_offset as usize).cast::<VmRef>()) };
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match &self.layouts().get(dst.layout_id).kind {
            VmLayoutKind::StrRef => {
                let followed = if let Some(guard) = unsafe { outer.dynamic_guard() } {
                    let nested = guard
                        .reference
                        .projection_next()
                        .map_err(|msg| BytecodeError::new(msg, span))?
                        .ok_or_else(|| {
                            BytecodeError::new("cannot dereference a non-reference value", span)
                        })?;
                    let (raw_ptr, len) = nested
                        .with_str(|s| (s.as_ptr(), s.len()))
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                    let next_guard = unsafe {
                        DynamicRefGuard::new(nested, guard.root_depth, guard.root_header)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    };
                    let text = if len == 0 {
                        ""
                    } else {
                        unsafe {
                            std::str::from_utf8_unchecked(std::slice::from_raw_parts(raw_ptr, len))
                        }
                    };
                    VmStrRef::new_dynamic(text, next_guard)
                } else {
                    let inner = unsafe { ptr::read(outer.target.as_ptr().cast::<VmStrRef>()) };
                    unsafe {
                        inner
                            .clone_ref()
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    }
                };
                self.exec_drop_register(base, src);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmStrRef>(), followed);
                    self.mark_slot_init(base, dst);
                }
                return Ok(());
            }
            VmLayoutKind::SliceRef { .. } => {
                let followed = if let Some(guard) = unsafe { outer.dynamic_guard() } {
                    let nested = guard
                        .reference
                        .projection_next()
                        .map_err(|msg| BytecodeError::new(msg, span))?
                        .ok_or_else(|| {
                            BytecodeError::new("cannot dereference a non-reference value", span)
                        })?;
                    let eff_mut = outer.is_mutable() && nested.mutable;
                    let len = nested
                        .with_borrowed_target(|read| match read {
                            rils_execution::value::borrowed::Read::View(view) => view
                                .sequence_len()
                                .ok()
                                .or_else(|| view.layout().ok().and_then(|l| l.field_count()))
                                .unwrap_or(0),
                            _ => 0,
                        })
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                    let next_guard = unsafe {
                        DynamicRefGuard::new(nested, guard.root_depth, guard.root_header)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    };
                    VmSliceRef::new_dynamic(len, next_guard, eff_mut)
                } else {
                    let inner = unsafe { ptr::read(outer.target.as_ptr().cast::<VmSliceRef>()) };
                    let eff_mut = outer.is_mutable() && inner.is_mutable();
                    unsafe {
                        inner
                            .reborrow(eff_mut)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    }
                };
                self.exec_drop_register(base, src);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmSliceRef>(), followed);
                    self.mark_slot_init(base, dst);
                }
                return Ok(());
            }
            _ => {}
        }
        let followed = if let Some(guard) = unsafe { outer.dynamic_guard() } {
            let nested = guard
                .reference
                .projection_next()
                .map_err(|msg| BytecodeError::new(msg, span))?
                .ok_or_else(|| {
                    BytecodeError::new("cannot dereference a non-reference value", span)
                })?;
            let eff_mut = outer.is_mutable() && nested.mutable;
            let next_guard = unsafe {
                DynamicRefGuard::new(nested, guard.root_depth, guard.root_header)
                    .map_err(|msg| BytecodeError::new(msg, span))?
            };
            VmRef::new_dynamic(next_guard, eff_mut)
        } else {
            let inner = unsafe { ptr::read(outer.target.as_ptr().cast::<VmRef>()) };
            let eff_mut = outer.is_mutable() && inner.is_mutable();
            unsafe {
                inner
                    .reborrow(eff_mut)
                    .map_err(|msg| BytecodeError::new(msg, span))?
            }
        };
        self.exec_drop_register(base, src);
        unsafe {
            ptr::write(dst_ptr.cast::<VmRef>(), followed);
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_deref(
        &self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let vm_ref = unsafe { ptr::read(base.add(src.byte_offset as usize).cast::<VmRef>()) };
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        let layouts = self.layouts();
        if let Some(guard) = unsafe { vm_ref.dynamic_guard() } {
            let effective_ref = if guard.reference.mutable != vm_ref.is_mutable() {
                Rc::new(
                    guard
                        .reference
                        .reborrow(vm_ref.is_mutable())
                        .map_err(|msg| BytecodeError::new(msg, span))?,
                )
            } else {
                Rc::clone(&guard.reference)
            };
            let value = effective_ref
                .read()
                .map_err(|msg| BytecodeError::new(msg, span))?;
            unsafe {
                bridge::value_to_slot_with_depth(
                    value,
                    dst_ptr,
                    dst.layout_id,
                    self.linked,
                    guard.root_depth,
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
            }
        } else {
            let target = vm_ref.target.as_ptr() as *const u8;
            if !unsafe { raw_ops::is_runtime_copy(target, dst.layout_id, layouts) } {
                return Err(BytecodeError::new(
                    "cannot move a non-Copy value out of a reference",
                    span,
                ));
            }
            if !vm_ref.is_mutable()
                && unsafe { raw_ops::contains_mutable_ref(target, dst.layout_id, layouts) }
            {
                return Err(BytecodeError::new(
                    "cannot extract a mutable reference through a shared reference",
                    span,
                ));
            }
            unsafe {
                raw_ops::copy_in_place(target, dst_ptr, dst.layout_id, layouts)
                    .map_err(|msg| BytecodeError::new(msg, span))?;
            }
        }
        self.exec_drop_register(base, src);
        unsafe { self.mark_slot_init(base, dst) };
        Ok(())
    }

    pub(super) fn exec_store_deref(
        &self,
        base: *mut u8,
        ref_slot: SlotRef,
        src: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let vm_ref = unsafe { ptr::read(base.add(ref_slot.byte_offset as usize).cast::<VmRef>()) };
        if !vm_ref.is_mutable() {
            return Err(BytecodeError::new("cannot assign to immutable local", span));
        }
        let layouts = self.layouts();
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        if let Some(guard) = unsafe { vm_ref.dynamic_guard() } {
            unsafe {
                raw_ops::check_no_ref_escape(src_ptr, src.layout_id, guard.root_depth, layouts)
                    .map_err(|msg| BytecodeError::new(msg, span))?;
            }
            let value = unsafe {
                bridge::slot_to_value_mode(src_ptr, src.layout_id, SlotReadMode::Move, self.linked)
                    .map_err(|msg| BytecodeError::new(msg, span))?
            };
            if src.drop_bit_len > 0 {
                unsafe {
                    raw_ops::bits_clear_range(
                        base.cast::<u64>(),
                        src.drop_bit_start,
                        src.drop_bit_len,
                    );
                }
            }
            guard
                .reference
                .write(value)
                .map_err(|error| assign_error(error, span))?;
        } else {
            let target = vm_ref.target.as_ptr();
            let target_depth = unsafe { vm_ref.frame_depth() };
            let inner_layout = match layouts.get(ref_slot.layout_id).kind {
                VmLayoutKind::VmRef { inner, .. } => inner,
                _ => src.layout_id,
            };
            if let Some(lease) = unsafe { vm_ref.container_lease() }
                && let Some(cell) = &lease.cell
                && let Err(msg) = cell.check_element_write()
            {
                return Err(BytecodeError::new(msg, span));
            }
            if let Some(header) = unsafe { vm_ref.stack_header() }
                && !unsafe { BorrowHeader::can_overwrite(header) }
            {
                return Err(BytecodeError::new(
                    "cannot replace a value while part of it is referenced",
                    span,
                ));
            }
            if unsafe { raw_ops::has_active_dynamic_borrows(target, inner_layout, layouts) } {
                return Err(BytecodeError::new(
                    "cannot replace a value while part of it is referenced",
                    span,
                ));
            }
            unsafe {
                raw_ops::check_no_ref_escape(src_ptr, src.layout_id, target_depth, layouts)
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                raw_ops::drop_fully_initialized(target, inner_layout, layouts);
                self.move_reg_into(base, src, target);
            }
        }
        self.exec_drop_register(base, ref_slot);
        Ok(())
    }

    /// Rare fallback for [`VmOp::DerefFieldCopy4`]/`8` when the `VmRef` is `Dynamic`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_deref_field_fallback(
        &mut self,
        base: *mut u8,
        plan: &FramePlan,
        places: &[super::super::vm_op::CompiledPlace],
        dst_off: u16,
        ref_off: u16,
        place_idx: u16,
        span: Span,
    ) -> Result<(), BytecodeError> {
        if place_idx != u16::MAX {
            let place = &places[usize::from(place_idx)];
            let layout_id = match place.steps.last() {
                Some(super::super::vm_op::CompiledPlaceStep::Field { layout_id, .. }) => *layout_id,
                Some(super::super::vm_op::CompiledPlaceStep::DerefRef { inner_layout }) => {
                    *inner_layout
                }
                _ => {
                    return Err(BytecodeError::new(
                        "invalid deref field fallback place",
                        span,
                    ));
                }
            };
            let dst = SlotRef {
                byte_offset: u32::from(dst_off),
                layout_id,
                drop_bit_start: 0,
                drop_bit_len: 0,
            };
            return self.exec_take_place(base, plan, dst, place, span);
        }
        // Fused `TakeLocal(&Copy) + Deref` fallback for `Dynamic` `VmRef`.
        let local_slot = plan
            .local_slots
            .iter()
            .find(|s| s.byte_offset == u32::from(ref_off))
            .ok_or_else(|| BytecodeError::new("invalid deref local fallback slot", span))?;
        let VmLayoutKind::VmRef { inner, .. } = self.layouts().get(local_slot.layout_id).kind
        else {
            return Err(BytecodeError::new(
                "cannot dereference a non-reference layout",
                span,
            ));
        };
        let vm_ref = unsafe { *base.add(usize::from(ref_off)).cast::<VmRef>() };
        let Some(guard) = (unsafe { vm_ref.dynamic_guard() }) else {
            return Err(BytecodeError::new("expected dynamic reference", span));
        };
        let effective_ref = if guard.reference.mutable != vm_ref.is_mutable() {
            Rc::new(
                guard
                    .reference
                    .reborrow(vm_ref.is_mutable())
                    .map_err(|msg| BytecodeError::new(msg, span))?,
            )
        } else {
            Rc::clone(&guard.reference)
        };
        let value = effective_ref
            .read()
            .map_err(|msg| BytecodeError::new(msg, span))?;
        unsafe {
            bridge::value_to_slot_with_depth(
                value,
                base.add(usize::from(dst_off)),
                inner,
                self.linked,
                guard.root_depth,
            )
            .map_err(|msg| BytecodeError::new(msg, span))?;
        }
        Ok(())
    }

    /// Rare fallback for [`VmOp::StoreDerefFieldCopy4`]/`8` when the `VmRef` is non-stack,
    /// immutable, or has active descendant borrows.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_store_deref_field_fallback(
        &mut self,
        base: *mut u8,
        plan: &FramePlan,
        places: &[super::super::vm_op::CompiledPlace],
        src_off: u16,
        place_idx: u16,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let place = &places[usize::from(place_idx)];
        let layout_id = match place.steps.last() {
            Some(super::super::vm_op::CompiledPlaceStep::Field { layout_id, .. }) => *layout_id,
            Some(super::super::vm_op::CompiledPlaceStep::DerefRef { inner_layout }) => {
                *inner_layout
            }
            _ => {
                return Err(BytecodeError::new(
                    "invalid store deref field fallback place",
                    span,
                ));
            }
        };
        let src = SlotRef {
            byte_offset: u32::from(src_off),
            layout_id,
            drop_bit_start: 0,
            drop_bit_len: 0,
        };
        self.exec_store_place(base, plan, place, src, span)
    }

    /// Outlined move/clone of an inline 24-byte `VmStrRef` so `run_loop` avoids 24B/32B stack
    /// temporaries and `Result<VmStrRef, String>` sret slots.
    #[inline(never)]
    pub(super) unsafe fn exec_copy_str_ref(
        base: *mut u8,
        dst_off: u16,
        src_off: u16,
        dst_bit_clone: u16,
        src_bit: u16,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let flags = base.cast::<u64>();
        if !unsafe { raw_ops::bit_get(flags, src_bit) } {
            return Err(BytecodeError::new(
                "use of moved or uninitialized local",
                span,
            ));
        }
        let is_clone = (dst_bit_clone & 0x8000) != 0;
        let dst_bit = dst_bit_clone & 0x7FFF;
        let value = if is_clone {
            unsafe { (*base.add(usize::from(src_off)).cast::<VmStrRef>()).clone_ref() }
                .map_err(|msg| BytecodeError::new(msg, span))?
        } else {
            unsafe {
                raw_ops::bit_clear(flags, src_bit);
                ptr::read(base.add(usize::from(src_off)).cast::<VmStrRef>())
            }
        };
        if unsafe { raw_ops::bit_get(flags, dst_bit) } {
            unsafe { (*base.add(usize::from(dst_off)).cast::<VmStrRef>()).drop_ref() };
        }
        unsafe {
            ptr::write(base.add(usize::from(dst_off)).cast::<VmStrRef>(), value);
            raw_ops::bit_set(flags, dst_bit);
        }
        Ok(())
    }
}
