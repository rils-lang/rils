//! Direct linear-frame execution of aggregate construction, Option/Result, TryResult,
//! ReadTag, and ProjectField `VmOp`s.

use std::{ptr, rc::Rc};

use rils_execution::value::{
    Declaration, Value,
    borrowed::{Read, with_raw_read},
    borrowed_sum,
    native_instance::NativeEnumVariant,
    sum,
};
use rils_frontend::standard_library::BuiltinEnumDeclaration;
use rils_value::DynamicPathStep;

use super::*;
use crate::{
    image::{
        VmLayoutKind,
        borrow::{DynamicRefGuard, VmRef},
        bridge, raw_ops,
        vm_op::SlotRef,
    },
    mir::MirFieldAccess,
};

impl VirtualMachine<'_> {
    /// Moves a register slot `src` directly into uninitialized destination bytes `dst_ptr`,
    /// clearing `src`'s drop bits in the active frame.
    #[inline]
    pub(in crate::image) unsafe fn move_reg_into(
        &self,
        base: *mut u8,
        src: SlotRef,
        dst_ptr: *mut u8,
    ) {
        let size = self.layouts().get(src.layout_id).size as usize;
        if src.drop_bit_len > 0 {
            unsafe {
                raw_ops::bits_clear_range(base.cast::<u64>(), src.drop_bit_start, src.drop_bit_len)
            };
        }
        if size > 0 {
            unsafe { ptr::copy_nonoverlapping(base.add(src.byte_offset as usize), dst_ptr, size) };
        }
    }

    /// Marks register `dst` as fully initialized in the active frame's drop-flag bitmap.
    #[inline]
    pub(in crate::image) unsafe fn mark_slot_init(&self, base: *mut u8, dst: SlotRef) {
        if dst.drop_bit_len > 0 {
            unsafe {
                raw_ops::bits_set_range(base.cast::<u64>(), dst.drop_bit_start, dst.drop_bit_len)
            };
        }
    }

    pub(super) fn exec_construct_struct(
        &self,
        base: *mut u8,
        dst: SlotRef,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let VmLayoutKind::Record { fields, .. } = &layouts.get(dst.layout_id).kind else {
            return Err(BytecodeError::new(
                "expected struct layout for ConstructStruct",
                span,
            ));
        };
        if fields.len() != args.len() {
            return Err(BytecodeError::new(
                "struct constructor field count mismatch",
                span,
            ));
        }
        let dst_base = unsafe { base.add(dst.byte_offset as usize) };
        for (field, &arg) in fields.iter().zip(args) {
            unsafe {
                self.move_reg_into(base, arg, dst_base.add(field.offset as usize));
            }
        }
        unsafe { self.mark_slot_init(base, dst) };
        Ok(())
    }

    pub(super) fn exec_construct_enum(
        &self,
        base: *mut u8,
        dst: SlotRef,
        variant: u32,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let dst_base = unsafe { base.add(dst.byte_offset as usize) };
        match &layouts.get(dst.layout_id).kind {
            VmLayoutKind::Option { item_offset, .. } => {
                // Builtin Option: variant 0 = None, variant 1 = Some(payload) (or check order).
                let is_some = !args.is_empty();
                unsafe { *dst_base = u8::from(is_some) };
                if let Some(&arg) = args.first() {
                    unsafe {
                        self.move_reg_into(base, arg, dst_base.add(*item_offset as usize));
                    }
                }
            }
            VmLayoutKind::Result { payload_offset, .. } => {
                unsafe { ptr::write(dst_base.cast::<u32>(), variant) };
                if let Some(&arg) = args.first() {
                    unsafe {
                        self.move_reg_into(base, arg, dst_base.add(*payload_offset as usize));
                    }
                }
            }
            VmLayoutKind::Variant {
                payload_offset,
                variants,
                ..
            } => {
                let case = variants
                    .get(variant as usize)
                    .ok_or_else(|| BytecodeError::new("enum variant index out of bounds", span))?;
                unsafe { ptr::write(dst_base.cast::<u32>(), variant) };
                let payload_base = unsafe { dst_base.add(*payload_offset as usize) };
                match &layouts.get(case.payload_layout).kind {
                    VmLayoutKind::Unit => {}
                    VmLayoutKind::Tuple { fields, .. } => {
                        if fields.len() != args.len() {
                            return Err(BytecodeError::new(
                                "enum variant field count mismatch",
                                span,
                            ));
                        }
                        for (field, &arg) in fields.iter().zip(args) {
                            unsafe {
                                self.move_reg_into(
                                    base,
                                    arg,
                                    payload_base.add(field.offset as usize),
                                );
                            }
                        }
                    }
                    _ => {
                        if let Some(&arg) = args.first() {
                            unsafe { self.move_reg_into(base, arg, payload_base) };
                        }
                    }
                }
            }
            _ => {
                return Err(BytecodeError::new(
                    "expected enum layout for ConstructEnum",
                    span,
                ));
            }
        }
        unsafe { self.mark_slot_init(base, dst) };
        Ok(())
    }

    pub(super) fn exec_build_tuple(
        &self,
        base: *mut u8,
        dst: SlotRef,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let VmLayoutKind::Tuple { fields, .. } = &layouts.get(dst.layout_id).kind else {
            return Err(BytecodeError::new(
                "expected tuple layout for BuildTuple",
                span,
            ));
        };
        if fields.len() != args.len() {
            return Err(BytecodeError::new("tuple element count mismatch", span));
        }
        let dst_base = unsafe { base.add(dst.byte_offset as usize) };
        for (field, &arg) in fields.iter().zip(args) {
            unsafe {
                self.move_reg_into(base, arg, dst_base.add(field.offset as usize));
            }
        }
        unsafe { self.mark_slot_init(base, dst) };
        Ok(())
    }

    pub(super) fn exec_build_array(
        &self,
        base: *mut u8,
        dst: SlotRef,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let VmLayoutKind::Array { length, stride, .. } = layouts.get(dst.layout_id).kind else {
            return Err(BytecodeError::new(
                "expected array layout for BuildArray",
                span,
            ));
        };
        if length != args.len() {
            return Err(BytecodeError::new("array element count mismatch", span));
        }
        let dst_base = unsafe { base.add(dst.byte_offset as usize) };
        for (index, &arg) in args.iter().enumerate() {
            unsafe {
                self.move_reg_into(base, arg, dst_base.add(index * (stride as usize)));
            }
        }
        unsafe { self.mark_slot_init(base, dst) };
        Ok(())
    }

    pub(super) fn exec_build_repeat_array(
        &self,
        base: *mut u8,
        dst: SlotRef,
        val: SlotRef,
        count_off: u32,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let VmLayoutKind::Array {
            item,
            length,
            stride,
            ..
        } = layouts.get(dst.layout_id).kind
        else {
            return Err(BytecodeError::new(
                "expected array layout for BuildRepeatArray",
                span,
            ));
        };
        let count = unsafe { ptr::read(base.add(count_off as usize).cast::<usize>()) };
        if count != length {
            return Err(BytecodeError::new(
                "array repeat count does not match declared array length",
                span,
            ));
        }
        let src_ptr = unsafe { base.add(val.byte_offset as usize) };
        if !unsafe { raw_ops::is_runtime_copy(src_ptr, val.layout_id, layouts) } {
            return Err(BytecodeError::new(
                "array repeat syntax requires a Copy value",
                span,
            ));
        }
        let dst_base = unsafe { base.add(dst.byte_offset as usize) };
        for index in 0..length {
            let elem_dst = unsafe { dst_base.add(index * (stride as usize)) };
            if let Err(msg) = unsafe { raw_ops::copy_in_place(src_ptr, elem_dst, item, layouts) } {
                for prev in (0..index).rev() {
                    unsafe {
                        raw_ops::drop_fully_initialized(
                            dst_base.add(prev * (stride as usize)),
                            item,
                            layouts,
                        );
                    }
                }
                return Err(BytecodeError::new(msg, span));
            }
        }
        // Consume the source temporary register now that copies have been written.
        unsafe {
            raw_ops::drop_in_place(
                src_ptr,
                val.layout_id,
                base.cast::<u64>(),
                val.drop_bit_start,
                layouts,
            );
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    #[inline]
    pub(super) fn exec_build_option_none(&self, base: *mut u8, dst: SlotRef) {
        unsafe {
            *base.add(dst.byte_offset as usize) = 0u8;
            self.mark_slot_init(base, dst);
        }
    }

    #[inline]
    pub(super) fn exec_build_option_some(
        &self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        item_offset: u32,
    ) {
        unsafe {
            let dst_base = base.add(dst.byte_offset as usize);
            self.move_reg_into(base, src, dst_base.add(item_offset as usize));
            *dst_base = 1u8;
            self.mark_slot_init(base, dst);
        }
    }

    #[inline]
    pub(super) fn exec_build_result_ok(
        &self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        payload_offset: u32,
    ) {
        unsafe {
            let dst_base = base.add(dst.byte_offset as usize);
            self.move_reg_into(base, src, dst_base.add(payload_offset as usize));
            ptr::write(dst_base.cast::<u32>(), 0u32);
            self.mark_slot_init(base, dst);
        }
    }

    #[inline]
    pub(super) fn exec_build_result_err(
        &self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        payload_offset: u32,
    ) {
        unsafe {
            let dst_base = base.add(dst.byte_offset as usize);
            self.move_reg_into(base, src, dst_base.add(payload_offset as usize));
            ptr::write(dst_base.cast::<u32>(), 1u32);
            self.mark_slot_init(base, dst);
        }
    }

    /// Executes `?` (`TryResult`): moves `Ok` into `dst` or propagates `Err` via `Return`.
    pub(super) fn exec_try_result(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        span: Span,
    ) -> Result<ReturnOutcome, BytecodeError> {
        let layouts = self.layouts();
        let VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } = layouts.get(src.layout_id).kind
        else {
            return Err(BytecodeError::new(
                "the `?` operator requires a Result operand",
                span,
            ));
        };
        let src_base = unsafe { base.add(src.byte_offset as usize) };
        let tag = unsafe { ptr::read(src_base.cast::<u32>()) };
        let payload_src = unsafe { src_base.add(payload_offset as usize) };
        if tag == 0 {
            let ok_size = layouts.get(ok).size as usize;
            if src.drop_bit_len > 0 {
                unsafe {
                    raw_ops::bits_clear_range(
                        base.cast::<u64>(),
                        src.drop_bit_start,
                        src.drop_bit_len,
                    );
                }
            }
            if ok_size > 0 {
                unsafe {
                    ptr::copy_nonoverlapping(
                        payload_src,
                        base.add(dst.byte_offset as usize),
                        ok_size,
                    );
                }
            }
            unsafe { self.mark_slot_init(base, dst) };
            return Ok(ReturnOutcome::Continue);
        }
        // Propagate Err(err_val) into the enclosing function's Result<U, E> return type!
        let fn_idx = self.frame().function as usize;
        let ret_layout_id = self.linked.frame_plans[fn_idx].return_layout;
        let VmLayoutKind::Result {
            err: ret_err,
            payload_offset: ret_payload_offset,
            ..
        } = layouts.get(ret_layout_id).kind
        else {
            return Err(BytecodeError::new(
                "the `?` operator requires a Result return type",
                span,
            ));
        };
        if layouts.get(ret_err).ty != layouts.get(err).ty {
            return Err(BytecodeError::new(
                format!(
                    "type mismatch: expected {}, found {}",
                    layouts.get(ret_err).ty,
                    layouts.get(err).ty
                ),
                span,
            ));
        }
        // Check local reference escape on the error payload before returning.
        let cur_depth = self.frame().depth;
        let max_allowed = cur_depth.saturating_sub(1);
        if cur_depth > 0 {
            unsafe {
                raw_ops::check_no_ref_escape(payload_src, err, max_allowed, layouts)
                    .map_err(|msg| BytecodeError::new(msg, span))?;
            }
        }
        // Build temporary Result<U, E> bytes in a stack buffer, clear source drop bit, then finish return!
        let ret_layout = layouts.get(ret_layout_id);
        let mut aligned_buf = vec![0u128; (ret_layout.size as usize).div_ceil(16).max(1)];
        let ret_buf = aligned_buf.as_mut_ptr().cast::<u8>();
        unsafe {
            ptr::write(ret_buf.cast::<u32>(), 1u32);
            let err_size = layouts.get(err).size as usize;
            if err_size > 0 {
                ptr::copy_nonoverlapping(
                    payload_src,
                    ret_buf.add(ret_payload_offset as usize),
                    err_size,
                );
            }
            if src.drop_bit_len > 0 {
                raw_ops::bits_clear_range(base.cast::<u64>(), src.drop_bit_start, src.drop_bit_len);
            }
        }
        self.finish_return_from_raw(ret_buf, ret_layout_id, span)
    }

    /// Reads the active variant tag of an enum, Option, or Result directly from a `VmRef` or owned value.
    pub(super) fn exec_read_tag(
        &self,
        base: *mut u8,
        dst_off: u32,
        src: SlotRef,
        type_id: u32,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        let (target_ptr, target_layout_id) = match layouts.get(src.layout_id).kind {
            VmLayoutKind::VmRef { inner, .. } => {
                let vm_ref = unsafe { ptr::read(src_ptr.cast::<VmRef>()) };
                if let Some(guard) = unsafe { vm_ref.dynamic_guard() } {
                    let tag = self.read_tag_dynamic(&guard.reference, type_id as usize, span)?;
                    unsafe { ptr::write(base.add(dst_off as usize).cast::<u32>(), tag) };
                    return Ok(());
                }
                (vm_ref.target.as_ptr() as *const u8, inner)
            }
            _ => (src_ptr as *const u8, src.layout_id),
        };
        let tag = match &layouts.get(target_layout_id).kind {
            VmLayoutKind::Option { .. } => {
                let is_some = unsafe { *target_ptr } == 1;
                let Some(RuntimeType::Enum(decl)) =
                    self.linked.linked_types().get(type_id as usize)
                else {
                    return Err(BytecodeError::new(
                        "read tag target is not an enum declaration",
                        span,
                    ));
                };
                if let Some(builtin) = BuiltinEnumDeclaration::named(&decl.name) {
                    let branch = if is_some {
                        rils_builtins::SumBranch::Some
                    } else {
                        rils_builtins::SumBranch::None
                    };
                    (0..builtin.variants.len())
                        .find(|&index| builtin.native_branch(index) == Some(branch))
                        .map_or(u32::MAX, |index| index as u32)
                } else {
                    u32::from(is_some)
                }
            }
            VmLayoutKind::Result { .. } => {
                let raw = unsafe { ptr::read(target_ptr.cast::<u32>()) };
                let Some(RuntimeType::Enum(decl)) =
                    self.linked.linked_types().get(type_id as usize)
                else {
                    return Err(BytecodeError::new(
                        "read tag target is not an enum declaration",
                        span,
                    ));
                };
                if let Some(builtin) = BuiltinEnumDeclaration::named(&decl.name) {
                    let branch = if raw == 0 {
                        rils_builtins::SumBranch::Ok
                    } else {
                        rils_builtins::SumBranch::Err
                    };
                    (0..builtin.variants.len())
                        .find(|&index| builtin.native_branch(index) == Some(branch))
                        .map_or(u32::MAX, |index| index as u32)
                } else {
                    raw
                }
            }
            VmLayoutKind::Variant {
                type_id: actual_tid,
                ..
            } => {
                if *actual_tid != type_id as usize {
                    u32::MAX
                } else {
                    unsafe { ptr::read(target_ptr.cast::<u32>()) }
                }
            }
            _ => u32::MAX,
        };
        unsafe { ptr::write(base.add(dst_off as usize).cast::<u32>(), tag) };
        Ok(())
    }

    /// Projects a struct field or enum/Option/Result variant payload directly on raw frame bytes
    /// (zero heap allocations for direct `VmRef` and owned stack values!).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_project_field(
        &self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        type_id: u32,
        variant: u32,
        field: u32,
        access: MirFieldAccess,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        let variant_opt = (variant != u32::MAX).then_some(variant as usize);
        let field_idx = field as usize;

        match layouts.get(src.layout_id).kind {
            VmLayoutKind::VmRef { inner, .. } => {
                let vm_ref = unsafe { ptr::read(src_ptr.cast::<VmRef>()) };
                if let Some(guard) = unsafe { vm_ref.dynamic_guard() } {
                    let projected = self.project_field_dynamic(
                        &guard.reference,
                        guard.root_depth,
                        type_id as usize,
                        variant_opt,
                        field_idx,
                        access,
                        span,
                    )?;
                    unsafe {
                        ptr::write(dst_ptr.cast::<VmRef>(), projected);
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                }
                let (byte_offset, header_delta) =
                    self.resolve_projection_offset(inner, variant_opt, field_idx, span)?;
                let mutable = matches!(access, MirFieldAccess::BorrowMut);
                let child_ref = unsafe {
                    vm_ref
                        .project_direct(byte_offset, header_delta, mutable)
                        .map_err(|msg| BytecodeError::new(msg, span))?
                };
                unsafe {
                    ptr::write(dst_ptr.cast::<VmRef>(), child_ref);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            _ => {
                // Owned scrutinee in register `src`.
                let (byte_offset, _) =
                    self.resolve_projection_offset(src.layout_id, variant_opt, field_idx, span)?;
                match access {
                    MirFieldAccess::Move => {
                        let field_src = unsafe { src_ptr.add(byte_offset as usize) };
                        let field_layout = layouts.get(dst.layout_id);
                        if unsafe { raw_ops::is_runtime_copy(field_src, dst.layout_id, layouts) } {
                            unsafe {
                                raw_ops::copy_in_place(field_src, dst_ptr, dst.layout_id, layouts)
                                    .map_err(|msg| BytecodeError::new(msg, span))?;
                            }
                        } else {
                            // Moving a non-Copy field out of an owned register during match bind:
                            // copy bytes out and clear the field's drop bit (or move from Option/Result/Variant).
                            if field_layout.size > 0 {
                                unsafe {
                                    ptr::copy_nonoverlapping(
                                        field_src,
                                        dst_ptr,
                                        field_layout.size as usize,
                                    );
                                }
                            }
                            self.clear_owned_projected_drop_bit(base, src, variant_opt, field_idx);
                        }
                        unsafe { self.mark_slot_init(base, dst) };
                        Ok(())
                    }
                    MirFieldAccess::BorrowShared | MirFieldAccess::BorrowMut => {
                        Err(BytecodeError::new(
                            "cannot borrow field directly from an owned register",
                            span,
                        ))
                    }
                }
            }
        }
    }

    fn resolve_projection_offset(
        &self,
        owner_layout_id: LayoutId,
        variant: Option<usize>,
        field_idx: usize,
        span: Span,
    ) -> Result<(u32, u16), BytecodeError> {
        let layouts = self.layouts();
        match &layouts.get(owner_layout_id).kind {
            VmLayoutKind::Record { fields, .. } | VmLayoutKind::Tuple { fields, .. } => {
                let f = fields.get(field_idx).ok_or_else(|| {
                    BytecodeError::new("projected field index out of bounds", span)
                })?;
                Ok((f.offset, f.borrow_node_offset))
            }
            VmLayoutKind::Array {
                item,
                length,
                stride,
                per_elem_borrow,
            } => {
                if field_idx >= *length {
                    return Err(BytecodeError::new(
                        "projected array element index out of bounds",
                        span,
                    ));
                }
                let byte_offset = u32::try_from(field_idx)
                    .ok()
                    .and_then(|idx| idx.checked_mul(*stride))
                    .ok_or_else(|| {
                        BytecodeError::new("projected array element offset overflow", span)
                    })?;
                let header_delta = if *per_elem_borrow {
                    let item_nodes = layouts.get(*item).borrow_nodes;
                    1u16.checked_add((field_idx as u16).saturating_mul(item_nodes))
                        .unwrap_or(0)
                } else {
                    0
                };
                Ok((byte_offset, header_delta))
            }
            VmLayoutKind::Option { item_offset, .. } => {
                if field_idx != 0 {
                    return Err(BytecodeError::new(
                        "Option payload projection index out of bounds",
                        span,
                    ));
                }
                Ok((*item_offset, 1))
            }
            VmLayoutKind::Result { payload_offset, .. } => {
                if field_idx != 0 {
                    return Err(BytecodeError::new(
                        "Result payload projection index out of bounds",
                        span,
                    ));
                }
                Ok((*payload_offset, 1))
            }
            VmLayoutKind::Variant {
                payload_offset,
                variants,
                ..
            } => {
                let v_idx = variant.ok_or_else(|| {
                    BytecodeError::new("enum field projection requires a variant index", span)
                })?;
                let case = variants
                    .get(v_idx)
                    .ok_or_else(|| BytecodeError::new("enum variant index out of bounds", span))?;
                let field_off = match &layouts.get(case.payload_layout).kind {
                    VmLayoutKind::Tuple { fields, .. } => {
                        fields
                            .get(field_idx)
                            .ok_or_else(|| {
                                BytecodeError::new("enum variant field index out of bounds", span)
                            })?
                            .offset
                    }
                    _ if field_idx == 0 => 0,
                    _ => {
                        return Err(BytecodeError::new(
                            "enum variant field index out of bounds",
                            span,
                        ));
                    }
                };
                Ok((*payload_offset + field_off, 1))
            }
            _ => Err(BytecodeError::new(
                "cannot project field on non-aggregate layout",
                span,
            )),
        }
    }

    fn clear_owned_projected_drop_bit(
        &self,
        base: *mut u8,
        src: SlotRef,
        variant: Option<usize>,
        field_idx: usize,
    ) {
        if src.drop_bit_len == 0 {
            return;
        }
        let layouts = self.layouts();
        let flags = base.cast::<u64>();
        match &layouts.get(src.layout_id).kind {
            VmLayoutKind::Record { fields, .. } | VmLayoutKind::Tuple { fields, .. } => {
                if let Some(f) = fields.get(field_idx) {
                    let f_bits = layouts.get(f.layout_id).drop_bits;
                    if f_bits > 0 {
                        unsafe {
                            raw_ops::bits_clear_range(
                                flags,
                                src.drop_bit_start + f.drop_bit_offset,
                                f_bits,
                            );
                        }
                    }
                }
            }
            VmLayoutKind::Array { length, .. } => {
                if *length <= 64 {
                    if field_idx < *length {
                        unsafe { raw_ops::bit_clear(flags, src.drop_bit_start + field_idx as u16) };
                    }
                } else {
                    unsafe { raw_ops::bit_clear(flags, src.drop_bit_start) };
                }
            }
            VmLayoutKind::Option { .. } | VmLayoutKind::Result { .. } => {
                unsafe { raw_ops::bit_clear(flags, src.drop_bit_start) };
            }
            VmLayoutKind::Variant { variants, .. } => {
                // Keep bit 0 (enum liveness) set and clear ONLY the moved field's payload bits
                // at `src.drop_bit_start + 1..` so wildcard non-Copy sibling fields still drop once
                // when `DropRegister(src)` runs, without double-dropping moved fields.
                if let Some(v_idx) = variant
                    && let Some(case) = variants.get(v_idx)
                {
                    let payload_layout = layouts.get(case.payload_layout);
                    match &payload_layout.kind {
                        VmLayoutKind::Tuple { fields, .. } => {
                            if let Some(f) = fields.get(field_idx) {
                                let f_bits = layouts.get(f.layout_id).drop_bits;
                                if f_bits > 0 {
                                    unsafe {
                                        raw_ops::bits_clear_range(
                                            flags,
                                            src.drop_bit_start + 1 + f.drop_bit_offset,
                                            f_bits,
                                        );
                                    }
                                }
                            }
                        }
                        _ => {
                            if payload_layout.drop_bits > 0 {
                                unsafe {
                                    raw_ops::bits_clear_range(
                                        flags,
                                        src.drop_bit_start + 1,
                                        payload_layout.drop_bits,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn read_tag_dynamic(
        &self,
        reference: &Rc<rils_execution::value::ReferenceValue>,
        type_id: usize,
        span: Span,
    ) -> Result<u32, BytecodeError> {
        let value = Value::from_reference(Rc::clone(reference));
        let Some(RuntimeType::Enum(decl)) = self.linked.linked_types().get(type_id) else {
            return Err(BytecodeError::new(
                "read tag target is not an enum declaration",
                span,
            ));
        };
        if let Some(builtin) = BuiltinEnumDeclaration::named(&decl.name)
            && builtin.native_branch(0).is_some()
        {
            let branch =
                sum::branch(&value).map_err(|message| BytecodeError::new(message, span))?;
            let tag = branch
                .and_then(|branch| {
                    (0..builtin.variants.len())
                        .find(|&index| builtin.native_branch(index) == Some(branch))
                })
                .map_or(u32::MAX, |index| index as u32);
            return Ok(tag);
        }
        with_raw_read(&value, |read| {
            read.with_referent(|read, r| {
                let Read::View(view) = read else {
                    return Ok(u32::MAX);
                };
                let target_codec;
                let codec = if let Some(r) = r {
                    target_codec = r.native_codec()?;
                    target_codec.as_deref()
                } else {
                    None
                };
                let layout = view.layout()?;
                let Some(Declaration::EnumType(actual_decl)) =
                    codec.and_then(|codec| codec.nominal_definition(layout.rils_type()))
                else {
                    return Ok(u32::MAX);
                };
                let index = view.variant_index()?;
                let active = NativeEnumVariant::new(actual_decl, index)?;
                if !bridge::enum_owner_matches(decl, &active)? {
                    return Ok(u32::MAX);
                }
                u32::try_from(index).map_err(|_| "enum variant index exceeds u32".to_owned())
            })?
        })
        .map_err(|message| BytecodeError::new(message, span))?
        .map_err(|message| BytecodeError::new(message, span))
    }

    #[allow(clippy::too_many_arguments)]
    fn project_field_dynamic(
        &self,
        reference: &Rc<rils_execution::value::ReferenceValue>,
        root_depth: u16,
        type_id: usize,
        variant: Option<usize>,
        field: usize,
        access: MirFieldAccess,
        span: Span,
    ) -> Result<VmRef, BytecodeError> {
        let value = Value::from_reference(Rc::clone(reference));
        let mutable = matches!(access, MirFieldAccess::BorrowMut) && reference.mutable;
        if let Some(variant_index) = variant
            && let Some(branch) = RuntimeType::native_pattern_branch(
                self.linked.linked_types(),
                type_id,
                variant_index,
            )
        {
            let projected = match access {
                MirFieldAccess::BorrowShared => borrowed_sum::payload(&value, branch),
                MirFieldAccess::BorrowMut => borrowed_sum::bind_payload(&value, branch),
                MirFieldAccess::Move => sum::bind_payload(&value, branch),
            }
            .map_err(|msg| BytecodeError::new(msg, span))?;
            let child_ref = projected.as_reference().ok_or_else(|| {
                BytecodeError::new("expected reference from dynamic sum projection", span)
            })?;
            let guard = unsafe { DynamicRefGuard::new(child_ref, root_depth, None) }
                .map_err(|msg| BytecodeError::new(msg, span))?;
            return Ok(VmRef::new_dynamic(guard, mutable));
        }
        let step = DynamicPathStep::Field(field);
        let child = match variant {
            Some(index) => reference
                .project_native_steps(&[DynamicPathStep::Variant(index), step], mutable)
                .map_err(|msg| BytecodeError::new(msg, span))?,
            None => reference
                .project_native_steps(&[step], mutable)
                .map_err(|msg| BytecodeError::new(msg, span))?,
        }
        .ok_or_else(|| BytecodeError::new("expected native field", span))?;
        let guard = unsafe { DynamicRefGuard::new(Rc::new(child), root_depth, None) }
            .map_err(|msg| BytecodeError::new(msg, span))?;
        Ok(VmRef::new_dynamic(guard, mutable))
    }

    /// Rare fallback for [`VmOp::ReadRefField4`]/`8` when the parent `VmRef` is `Dynamic`.
    pub(super) fn exec_read_ref_field_dynamic(
        &self,
        base: *mut u8,
        dst_off: u16,
        cold_op: &super::super::vm_op::ColdOp,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let ref_slot = match *cold_op {
            super::super::vm_op::ColdOp::ProjectField {
                dst,
                src,
                type_id,
                variant,
                field,
                access,
            } => {
                self.exec_project_field(base, dst, src, type_id, variant, field, access, span)?;
                dst
            }
            super::super::vm_op::ColdOp::ProjectElement {
                dst,
                src,
                index,
                access,
            } => {
                self.exec_project_field(base, dst, src, u32::MAX, u32::MAX, index, access, span)?;
                dst
            }
            _ => {
                return Err(BytecodeError::new(
                    "invalid ReadRefField dynamic fallback",
                    span,
                ));
            }
        };
        let VmLayoutKind::VmRef { inner, .. } = self.layouts().get(ref_slot.layout_id).kind else {
            return Err(BytecodeError::new(
                "expected reference layout in ReadRefField fallback",
                span,
            ));
        };
        let dst = SlotRef {
            byte_offset: u32::from(dst_off),
            layout_id: inner,
            drop_bit_start: 0,
            drop_bit_len: 0,
        };
        self.exec_deref(base, dst, ref_slot, span)
    }
}
