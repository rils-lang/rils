//! Stage 3 boundary bridge for `CallNative`, `CallImport`, `BuildRange`, non-numeric
//! `Unary`/`Binary` trait dispatch, `IntoIterator`, `IteratorNext`, and formatting.
//!
//! Includes zero-`Value` fast paths for common `Option` / `Result` / `String` / primitive
//! operations, and zero-clone in-place `StorageSlot` write-back for `&mut` native receivers.

use std::{cell::RefCell, ptr, rc::Rc};

use rils_execution::{
    environment::StorageSlot,
    value::{ReferenceValue, Value},
};
use rils_frontend::format::FormatSpec;
use rils_native::LayoutId;

use super::*;
use crate::{
    ast::{BinaryOp, UnaryOp},
    image::{
        BytecodeTraitImplementation, VmLayoutKind,
        borrow::{BorrowHeader, VmRef, VmSliceRef, VmStrRef},
        bridge::{self, SlotReadMode},
        instance::LinkedBytecodeInner,
        raw_ops,
        vm_op::SlotRef,
    },
    types::Type,
};

thread_local! {
    static PLACEHOLDER_UNIT: Value = Value::from(crate::value::native_unit());
}

#[inline]
fn placeholder_unit() -> Value {
    PLACEHOLDER_UNIT.with(Value::clone)
}

struct WriteBackEntry {
    target: *mut u8,
    layout_id: LayoutId,
    slot: Rc<RefCell<StorageSlot>>,
    inline_value: bool,
}

/// RAII guard restoring every mutable linear-stack receiver moved into a temporary `StorageSlot`
/// for a `CallNative` invocation, even if the call or a re-entrant callback returns an error.
///
/// Uses an inline slot for the common 1-receiver case (`&mut self`) to avoid heap `Vec` allocation.
struct NativeWriteBackGuard<'a> {
    first: Option<WriteBackEntry>,
    extra: Vec<WriteBackEntry>,
    linked: &'a Rc<LinkedBytecodeInner>,
    committed: bool,
}

impl<'a> NativeWriteBackGuard<'a> {
    #[inline]
    fn new(linked: &'a Rc<LinkedBytecodeInner>) -> Self {
        Self {
            first: None,
            extra: Vec::new(),
            linked,
            committed: false,
        }
    }

    #[inline]
    fn find_existing(
        &self,
        target: *mut u8,
        layout_id: LayoutId,
    ) -> Option<Rc<RefCell<StorageSlot>>> {
        if let Some(e) = &self.first
            && e.target == target
            && e.layout_id == layout_id
        {
            return Some(Rc::clone(&e.slot));
        }
        self.extra
            .iter()
            .find(|e| e.target == target && e.layout_id == layout_id)
            .map(|e| Rc::clone(&e.slot))
    }

    #[inline]
    fn push(&mut self, entry: WriteBackEntry) {
        if self.first.is_none() {
            self.first = Some(entry);
        } else {
            self.extra.push(entry);
        }
    }

    #[inline]
    fn commit(&mut self, span: Span) -> Result<(), BytecodeError> {
        self.committed = true;
        let mut first_err: Option<BytecodeError> = None;
        if let Some(entry) = self.first.take()
            && let Err(msg) = write_back_entry(entry, self.linked)
        {
            first_err = Some(BytecodeError::new(msg, span));
        }
        if !self.extra.is_empty() {
            for entry in std::mem::take(&mut self.extra) {
                if let Err(msg) = write_back_entry(entry, self.linked)
                    && first_err.is_none()
                {
                    first_err = Some(BytecodeError::new(msg, span));
                }
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
}

impl Drop for NativeWriteBackGuard<'_> {
    fn drop(&mut self) {
        if !self.committed {
            if let Some(entry) = self.first.take() {
                let _ = write_back_entry(entry, self.linked);
            }
            for entry in std::mem::take(&mut self.extra) {
                let _ = write_back_entry(entry, self.linked);
            }
        }
    }
}

fn write_back_entry(entry: WriteBackEntry, linked: &Rc<LinkedBytecodeInner>) -> Result<(), String> {
    let value = match Rc::try_unwrap(entry.slot) {
        Ok(cell) => cell
            .into_inner()
            .into_inner_value()
            .ok_or_else(|| "native call left mutable receiver uninitialized".to_owned())?,
        Err(shared) => shared
            .borrow()
            .peek_raw()
            .cloned()
            .ok_or_else(|| "native call left mutable receiver uninitialized".to_owned())?,
    };
    if entry.inline_value {
        // Target holds a temporary `unit` placeholder while moved out; replace it back.
        unsafe {
            *entry.target.cast::<Value>() = value;
        }
        Ok(())
    } else {
        unsafe { bridge::value_to_slot(value, entry.target, entry.layout_id, linked) }
    }
}

/// Computes a 64-bit bitmask once at link time where bit `i` is `1` iff parameter `i` of native
/// `symbol` expects a reference receiver/parameter (vs. a generic by-value parameter `T`
/// instantiated with `&T` / `&mut T`).
pub(in crate::image) fn native_ref_param_mask(symbol: &str) -> u64 {
    let mut mask = 0u64;
    if let Some(member) = rils_builtins::native_member(symbol) {
        if let Some(receiver) = member.receiver {
            if matches!(
                receiver,
                rils_builtins::ReceiverMode::Shared | rils_builtins::ReceiverMode::Mutable
            ) {
                mask |= 1u64;
            }
            if let Some(sig) = member.signature {
                for (i, param) in sig.parameters.iter().enumerate().take(63) {
                    if matches!(
                        param,
                        rils_builtins::TypePattern::Reference { .. }
                            | rils_builtins::TypePattern::KeyRef(_)
                    ) {
                        mask |= 1u64 << (i + 1);
                    }
                }
            }
            return mask;
        }
        if let Some(sig) = member.signature {
            for (i, param) in sig.parameters.iter().enumerate().take(64) {
                if matches!(param, rils_builtins::TypePattern::Reference { .. }) {
                    mask |= 1u64 << i;
                }
            }
        }
        return mask;
    }
    if let Some(func) = rils_builtins::native_function(symbol) {
        if let Some(sig) = func.signature {
            for (i, param) in sig.parameters.iter().enumerate().take(64) {
                if matches!(param, rils_builtins::TypePattern::Reference { .. }) {
                    mask |= 1u64 << i;
                }
            }
        }
        return mask;
    }
    if let Some((intrinsic, _)) = rils_builtins::intrinsic_by_symbol(symbol) {
        if intrinsic.kind == rils_builtins::IntrinsicKind::Method {
            mask |= 1u64;
            for (i, param) in intrinsic.signature.parameters.iter().enumerate().take(63) {
                if matches!(param, rils_builtins::TypePattern::Reference { .. }) {
                    mask |= 1u64 << (i + 1);
                }
            }
            return mask;
        }
        for (i, param) in intrinsic.signature.parameters.iter().enumerate().take(64) {
            if matches!(param, rils_builtins::TypePattern::Reference { .. }) {
                mask |= 1u64 << i;
            }
        }
        return mask;
    }
    u64::MAX
}

#[inline]
fn is_native_ref_param(mask: u64, arg_idx: usize) -> bool {
    arg_idx < 64 && ((mask >> arg_idx) & 1) != 0
}

#[inline]
fn merge_ref_depth(acc: Option<u16>, depth: u16) -> Option<u16> {
    if depth == BorrowHeader::STATIC_DEPTH {
        acc.or(Some(BorrowHeader::STATIC_DEPTH))
    } else {
        match acc {
            None | Some(BorrowHeader::STATIC_DEPTH) => Some(depth),
            Some(prev) => Some(prev.max(depth)),
        }
    }
}

impl VirtualMachine<'_> {
    pub(in crate::image) fn exec_call_native(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        import: u32,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let import_idx = import as usize;

        let layouts = &self.linked.layout_table;
        let ref_param_mask = self.linked.native_ref_param_masks[import_idx];
        let flags = base.cast::<u64>();
        let mut ref_depth_acc: Option<u16> = None;
        let mut inline_ref_slots: [Option<SlotRef>; 4] = [None; 4];
        let mut inline_ref_len = 0usize;
        let mut extra_ref_slots: Vec<SlotRef> = Vec::new();
        let mut value_args: Vec<Value> = Vec::with_capacity(args.len());
        let mut write_backs = NativeWriteBackGuard::new(self.linked);

        for (arg_idx, &arg) in args.iter().enumerate() {
            let arg_ptr = unsafe { base.add(arg.byte_offset as usize) };
            match layouts.get(arg.layout_id).kind {
                VmLayoutKind::VmRef { mutable, inner }
                    if is_native_ref_param(ref_param_mask, arg_idx) =>
                {
                    let vm_ref = unsafe { ptr::read(arg_ptr.cast::<VmRef>()) };
                    ref_depth_acc = merge_ref_depth(ref_depth_acc, unsafe { vm_ref.frame_depth() });
                    if inline_ref_len < inline_ref_slots.len() {
                        inline_ref_slots[inline_ref_len] = Some(arg);
                        inline_ref_len += 1;
                    } else {
                        extra_ref_slots.push(arg);
                    }

                    if let Some(guard) = unsafe { vm_ref.dynamic_guard() } {
                        let eff_ref = if guard.reference.mutable != vm_ref.is_mutable() {
                            Rc::new(
                                guard
                                    .reference
                                    .reborrow(vm_ref.is_mutable())
                                    .map_err(|msg| BytecodeError::new(msg, span))?,
                            )
                        } else {
                            Rc::clone(&guard.reference)
                        };
                        value_args.push(Value::from_reference(eff_ref));
                    } else {
                        let target = vm_ref.target.as_ptr();
                        let eff_mut = mutable && vm_ref.is_mutable();
                        if let Some(existing) = write_backs.find_existing(target, inner) {
                            value_args.push(Value::from_reference(Rc::new(
                                ReferenceValue::new_storage(existing, eff_mut),
                            )));
                            continue;
                        }
                        let is_inline_val = matches!(
                            layouts.get(inner).kind,
                            VmLayoutKind::Sequence { .. }
                                | VmLayoutKind::RustLeaf
                                | VmLayoutKind::Opaque
                        );
                        if eff_mut {
                            if !is_inline_val
                                && let Some(header) = unsafe { vm_ref.stack_header() }
                                && !unsafe { BorrowHeader::can_overwrite(header) }
                            {
                                return Err(BytecodeError::new(
                                    "cannot replace a value while part of it is referenced",
                                    span,
                                ));
                            }
                            if !is_inline_val
                                && unsafe {
                                    raw_ops::has_active_dynamic_borrows(target, inner, layouts)
                                }
                            {
                                return Err(BytecodeError::new(
                                    "cannot replace a value while part of it is referenced",
                                    span,
                                ));
                            }
                            let val = if is_inline_val {
                                unsafe { ptr::replace(target.cast::<Value>(), placeholder_unit()) }
                            } else {
                                unsafe {
                                    bridge::slot_to_value_mode(
                                        target,
                                        inner,
                                        SlotReadMode::Move,
                                        self.linked,
                                    )
                                    .map_err(|msg| BytecodeError::new(msg, span))?
                                }
                            };
                            let tmp_slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
                            tmp_slot.borrow_mut().initialize(val);
                            write_backs.push(WriteBackEntry {
                                target,
                                layout_id: inner,
                                slot: Rc::clone(&tmp_slot),
                                inline_value: is_inline_val,
                            });
                            value_args.push(Value::from_reference(Rc::new(
                                ReferenceValue::new_storage(tmp_slot, true),
                            )));
                        } else if is_inline_val {
                            // Promote inline DynamicObject to Shared in place so shared `&self`
                            // iterators/refs (`v.iter()`, `v.get(0)`) share the exact same
                            // DynamicObject handle and propagate `has_active_references()` back!
                            let target_val = unsafe { &mut *target.cast::<Value>() };
                            if let Value::Dynamic(object) = target_val
                                && object.is_inline()
                            {
                                let Value::Dynamic(object) =
                                    std::mem::replace(target_val, placeholder_unit())
                                else {
                                    unreachable!()
                                };
                                *target_val = Value::Dynamic(object.into_shared());
                            }
                            let tmp_slot = Rc::new(RefCell::new(StorageSlot::uninitialized(false)));
                            tmp_slot.borrow_mut().initialize(target_val.clone());
                            value_args.push(Value::from_reference(Rc::new(
                                ReferenceValue::new_storage(tmp_slot, false),
                            )));
                        } else {
                            let val = unsafe {
                                bridge::slot_to_value_mode(
                                    target,
                                    inner,
                                    SlotReadMode::Snapshot,
                                    self.linked,
                                )
                                .map_err(|msg| BytecodeError::new(msg, span))?
                            };
                            let tmp_slot = Rc::new(RefCell::new(StorageSlot::uninitialized(false)));
                            tmp_slot.borrow_mut().initialize(val);
                            value_args.push(Value::from_reference(Rc::new(
                                ReferenceValue::new_storage(tmp_slot, false),
                            )));
                        }
                    }
                }
                _ => {
                    let val = unsafe {
                        bridge::slot_to_value_mode(
                            arg_ptr,
                            arg.layout_id,
                            SlotReadMode::Move,
                            self.linked,
                        )
                        .map_err(|msg| BytecodeError::new(msg, span))?
                    };
                    if arg.drop_bit_len > 0 {
                        unsafe {
                            raw_ops::bits_clear_range(flags, arg.drop_bit_start, arg.drop_bit_len);
                        }
                    }
                    value_args.push(val);
                }
            }
        }

        let linked_clone = Rc::clone(self.linked);
        let target = &linked_clone.module.native_targets[import_idx];
        let expected = target.needs_result_type().then_some(
            &linked_clone.module.native_imports[import_idx]
                .signature
                .return_type,
        );
        let call_result = self.invoke_native(target, value_args, expected, span);

        // Always write back mutable receivers BEFORE dropping reference args or checking errors.
        let commit_result = write_backs.commit(span);
        for slot in inline_ref_slots.into_iter().take(inline_ref_len).flatten() {
            self.exec_drop_register(base, slot);
        }
        for arg in extra_ref_slots {
            self.exec_drop_register(base, arg);
        }
        let value = call_result?;
        commit_result?;

        let default_ref_depth = ref_depth_acc.unwrap_or(BorrowHeader::STATIC_DEPTH);
        unsafe {
            bridge::value_to_slot_with_depth(
                value,
                base.add(dst.byte_offset as usize),
                dst.layout_id,
                self.linked,
                default_ref_depth,
            )
            .map_err(|msg| BytecodeError::new(msg, span))?;
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_call_import(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        import: u32,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let import_idx = import as usize;
        // Zero-boxing fast path for built-in `core::assert(cond[, msg])`.
        if self.linked.imports[import_idx]
            .context
            .as_ref()
            .is_some_and(|(sym, _)| *sym == "core::assert")
            && !args.is_empty()
            && matches!(
                self.layouts().get(args[0].layout_id).kind,
                VmLayoutKind::Bool
            )
            && matches!(self.layouts().get(dst.layout_id).kind, VmLayoutKind::Unit)
        {
            let cond = unsafe { ptr::read(base.add(args[0].byte_offset as usize).cast::<bool>()) };
            if cond {
                for &arg in &args[1..] {
                    self.exec_drop_register(base, arg);
                }
                return Ok(());
            }
            if args.len() == 1 {
                return Err(BytecodeError::new("assertion failed", span));
            }
        }
        // Zero-`Value` fast path for strongly-typed and raw host functions.
        if let crate::image::host::HostBindingKind::TypedRaw(ref raw_fn) =
            self.linked.imports[import_idx].kind
        {
            let raw_fn = Rc::clone(raw_fn);
            return self.exec_call_import_raw(base, dst, raw_fn.as_ref(), args, span);
        }
        let flags = base.cast::<u64>();
        let mut value_args = Vec::with_capacity(args.len());
        for &arg in args {
            let arg_ptr = unsafe { base.add(arg.byte_offset as usize) };
            let val = unsafe {
                bridge::slot_to_value_mode(arg_ptr, arg.layout_id, SlotReadMode::Move, self.linked)
                    .map_err(|msg| BytecodeError::new(msg, span))?
            };
            if arg.drop_bit_len > 0 {
                unsafe { raw_ops::bits_clear_range(flags, arg.drop_bit_start, arg.drop_bit_len) };
            }
            value_args.push(val);
        }

        let linked_clone = Rc::clone(self.linked);
        let declaration = &linked_clone.module.imports[import_idx];
        if let Some(parameters) = &declaration.signature.parameters {
            for (parameter, argument) in parameters.iter().zip(&value_args) {
                if !parameter.accepts(argument) {
                    return Err(BytecodeError::new(
                        format!(
                            "import `{}` argument expects {}, found {}",
                            declaration.name,
                            parameter,
                            argument.type_name()
                        ),
                        span,
                    ));
                }
            }
        }
        let prepared = rils_execution::native_arguments::prepare(
            Some(&declaration.signature),
            value_args,
            |value, spec| self.format_value(value, spec, span),
        )?;
        let result = self.invoke_import(import_idx, prepared, span)?;
        if !declaration.signature.return_type.accepts(&result) {
            return Err(BytecodeError::new(
                format!(
                    "import `{}` returned {}, expected {}",
                    declaration.name,
                    result.type_name(),
                    declaration.signature.return_type
                ),
                span,
            ));
        }
        unsafe {
            bridge::value_to_slot(
                result,
                base.add(dst.byte_offset as usize),
                dst.layout_id,
                self.linked,
            )
            .map_err(|msg| BytecodeError::new(msg, span))?;
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    fn exec_call_import_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        raw_fn: &crate::image::typed_host::RawHostFn,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        use rils_native::RawSlot;

        let layouts = &self.linked.layout_table;
        let flags = base.cast::<u64>();
        let mut stack_slots: [RawSlot; 8] = [RawSlot {
            ptr: ptr::null_mut(),
            layout_id: LayoutId(0),
            is_ref: false,
        }; 8];
        let mut overflow_slots = Vec::new();
        let raw_slots: &[RawSlot] = if args.len() <= stack_slots.len() {
            for (i, &arg) in args.iter().enumerate() {
                let is_ref = matches!(
                    layouts.get(arg.layout_id).kind,
                    VmLayoutKind::VmRef { .. }
                        | VmLayoutKind::StrRef
                        | VmLayoutKind::SliceRef { .. }
                );
                if !is_ref && arg.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(flags, arg.drop_bit_start, arg.drop_bit_len);
                    }
                }
                stack_slots[i] = RawSlot {
                    ptr: unsafe { base.add(arg.byte_offset as usize) },
                    layout_id: arg.layout_id,
                    is_ref,
                };
            }
            &stack_slots[..args.len()]
        } else {
            for &arg in args {
                let is_ref = matches!(
                    layouts.get(arg.layout_id).kind,
                    VmLayoutKind::VmRef { .. }
                        | VmLayoutKind::StrRef
                        | VmLayoutKind::SliceRef { .. }
                );
                if !is_ref && arg.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(flags, arg.drop_bit_start, arg.drop_bit_len);
                    }
                }
                overflow_slots.push(RawSlot {
                    ptr: unsafe { base.add(arg.byte_offset as usize) },
                    layout_id: arg.layout_id,
                    is_ref,
                });
            }
            &overflow_slots
        };
        let dst_slot = RawSlot {
            ptr: unsafe { base.add(dst.byte_offset as usize) },
            layout_id: dst.layout_id,
            is_ref: false,
        };
        let result = {
            let mut ctx = crate::image::raw_native::VmRawContext { vm: self, span };
            raw_fn(&mut ctx, raw_slots, dst_slot)
        };
        for &arg in args {
            if matches!(
                self.layouts().get(arg.layout_id).kind,
                VmLayoutKind::VmRef { .. } | VmLayoutKind::StrRef | VmLayoutKind::SliceRef { .. }
            ) && arg.drop_bit_len > 0
            {
                self.exec_drop_register(base, arg);
            }
        }
        result.map_err(|err| BytecodeError::new(err.message, span))?;
        unsafe { self.mark_slot_init(base, dst) };
        Ok(())
    }

    pub(super) fn exec_build_range(
        &self,
        base: *mut u8,
        dst: SlotRef,
        start: SlotRef,
        end: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let flags = base.cast::<u64>();
        let s = unsafe {
            bridge::slot_to_value_mode(
                base.add(start.byte_offset as usize),
                start.layout_id,
                SlotReadMode::Move,
                self.linked,
            )
            .map_err(|msg| BytecodeError::new(msg, span))?
        };
        if start.drop_bit_len > 0 {
            unsafe { raw_ops::bits_clear_range(flags, start.drop_bit_start, start.drop_bit_len) };
        }
        let e = unsafe {
            bridge::slot_to_value_mode(
                base.add(end.byte_offset as usize),
                end.layout_id,
                SlotReadMode::Move,
                self.linked,
            )
            .map_err(|msg| BytecodeError::new(msg, span))?
        };
        if end.drop_bit_len > 0 {
            unsafe { raw_ops::bits_clear_range(flags, end.drop_bit_start, end.drop_bit_len) };
        }
        let range = self
            .linked
            .native_context
            .syntax_constructor("range", vec![s, e])
            .map_err(|msg| BytecodeError::new(msg, span))?;
        unsafe {
            bridge::value_to_slot(
                range,
                base.add(dst.byte_offset as usize),
                dst.layout_id,
                self.linked,
            )
            .map_err(|msg| BytecodeError::new(msg, span))?;
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_unary_fallback(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        operator: UnaryOp,
        operand: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let flags = base.cast::<u64>();
        let val = unsafe {
            bridge::slot_to_value_mode(
                base.add(operand.byte_offset as usize),
                operand.layout_id,
                SlotReadMode::Move,
                self.linked,
            )
            .map_err(|msg| BytecodeError::new(msg, span))?
        };
        if operand.drop_bit_len > 0 {
            unsafe {
                raw_ops::bits_clear_range(flags, operand.drop_bit_start, operand.drop_bit_len);
            }
        }
        let (trait_name, method) = rils_builtins::unary_operator_contract(operator)
            .ok_or_else(|| BytecodeError::new("dereference requires a place instruction", span))?;
        let out = self
            .invoke_owned_trait(val, &Type::named(trait_name), method, vec![], span)?
            .ok_or_else(|| {
                BytecodeError::new(format!("no applicable `{trait_name}` implementation"), span)
            })?;
        unsafe {
            bridge::value_to_slot(
                out,
                base.add(dst.byte_offset as usize),
                dst.layout_id,
                self.linked,
            )
            .map_err(|msg| BytecodeError::new(msg, span))?;
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_binary_fallback(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        left: SlotRef,
        operator: BinaryOp,
        right: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let left_ptr = unsafe { base.add(left.byte_offset as usize) };
        let right_ptr = unsafe { base.add(right.byte_offset as usize) };
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };

        // Fast paths on raw linear slots for bool, char, and String (0 Value boxing!).
        match (
            &layouts.get(left.layout_id).kind,
            &layouts.get(right.layout_id).kind,
        ) {
            (VmLayoutKind::Bool, VmLayoutKind::Bool) => {
                let a = unsafe { *left_ptr.cast::<bool>() };
                let b = unsafe { *right_ptr.cast::<bool>() };
                let res = match operator {
                    BinaryOp::BitAnd => Some(a & b),
                    BinaryOp::BitOr => Some(a | b),
                    BinaryOp::BitXor => Some(a ^ b),
                    BinaryOp::Equal => Some(a == b),
                    BinaryOp::NotEqual => Some(a != b),
                    BinaryOp::Less => Some(!a && b),
                    BinaryOp::LessEqual => Some(a <= b),
                    BinaryOp::Greater => Some(a && !b),
                    BinaryOp::GreaterEqual => Some(a >= b),
                    _ => None,
                };
                if let Some(r) = res {
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), r) };
                    return Ok(());
                }
            }
            (VmLayoutKind::Integer(kind), VmLayoutKind::Integer(IntegerType::U32))
                if matches!(operator, BinaryOp::ShiftLeft | BinaryOp::ShiftRight) =>
            {
                let shift = unsafe { ptr::read(right_ptr.cast::<u32>()) };
                macro_rules! raw_shift {
                    ($t:ty) => {{
                        let a = unsafe { ptr::read(left_ptr.cast::<$t>()) };
                        let r = match operator {
                            BinaryOp::ShiftLeft => a.checked_shl(shift),
                            BinaryOp::ShiftRight => a.checked_shr(shift),
                            _ => unreachable!(),
                        }
                        .ok_or_else(|| BytecodeError::new("integer overflow", span))?;
                        unsafe { ptr::write(dst_ptr.cast::<$t>(), r) };
                    }};
                }
                match kind {
                    IntegerType::I8 => raw_shift!(i8),
                    IntegerType::I16 => raw_shift!(i16),
                    IntegerType::I32 => raw_shift!(i32),
                    IntegerType::I64 => raw_shift!(i64),
                    IntegerType::I128 => raw_shift!(i128),
                    IntegerType::Isize => raw_shift!(isize),
                    IntegerType::U8 => raw_shift!(u8),
                    IntegerType::U16 => raw_shift!(u16),
                    IntegerType::U32 => raw_shift!(u32),
                    IntegerType::U64 => raw_shift!(u64),
                    IntegerType::U128 => raw_shift!(u128),
                    IntegerType::Usize => raw_shift!(usize),
                }
                return Ok(());
            }
            (VmLayoutKind::Char, VmLayoutKind::Char) => {
                let a = unsafe { ptr::read(left_ptr.cast::<char>()) };
                let b = unsafe { ptr::read(right_ptr.cast::<char>()) };
                let res = match operator {
                    BinaryOp::Equal => Some(a == b),
                    BinaryOp::NotEqual => Some(a != b),
                    BinaryOp::Less => Some(a < b),
                    BinaryOp::LessEqual => Some(a <= b),
                    BinaryOp::Greater => Some(a > b),
                    BinaryOp::GreaterEqual => Some(a >= b),
                    _ => None,
                };
                if let Some(r) = res {
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), r) };
                    return Ok(());
                }
            }
            (VmLayoutKind::StrRef, VmLayoutKind::StrRef) => {
                let a_ref = unsafe { *left_ptr.cast::<VmStrRef>() };
                let b_ref = unsafe { *right_ptr.cast::<VmStrRef>() };
                let res = match operator {
                    BinaryOp::Equal => Some(unsafe { a_ref.as_str() == b_ref.as_str() }),
                    BinaryOp::NotEqual => Some(unsafe { a_ref.as_str() != b_ref.as_str() }),
                    BinaryOp::Less => Some(unsafe { a_ref.as_str() < b_ref.as_str() }),
                    BinaryOp::LessEqual => Some(unsafe { a_ref.as_str() <= b_ref.as_str() }),
                    BinaryOp::Greater => Some(unsafe { a_ref.as_str() > b_ref.as_str() }),
                    BinaryOp::GreaterEqual => Some(unsafe { a_ref.as_str() >= b_ref.as_str() }),
                    _ => None,
                };
                if let Some(r) = res {
                    self.exec_drop_register(base, left);
                    self.exec_drop_register(base, right);
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), r) };
                    return Ok(());
                }
            }
            (VmLayoutKind::String, VmLayoutKind::StrRef) if operator == BinaryOp::Add => {
                let flags = base.cast::<u64>();
                let mut a = unsafe { ptr::read(left_ptr.cast::<VmString>()) };
                if left.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(flags, left.drop_bit_start, left.drop_bit_len);
                    }
                }
                let b_ref = unsafe { *right_ptr.cast::<VmStrRef>() };
                a.push_str(unsafe { b_ref.as_str() });
                self.exec_drop_register(base, right);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), a);
                    self.mark_slot_init(base, dst);
                }
                return Ok(());
            }
            (VmLayoutKind::String, VmLayoutKind::StrRef) => {
                let a = unsafe { (*left_ptr.cast::<VmString>()).as_str() };
                let b_ref = unsafe { *right_ptr.cast::<VmStrRef>() };
                let b = unsafe { b_ref.as_str() };
                let res = match operator {
                    BinaryOp::Equal => Some(a == b),
                    BinaryOp::NotEqual => Some(a != b),
                    BinaryOp::Less => Some(a < b),
                    BinaryOp::LessEqual => Some(a <= b),
                    BinaryOp::Greater => Some(a > b),
                    BinaryOp::GreaterEqual => Some(a >= b),
                    _ => None,
                };
                if let Some(r) = res {
                    self.exec_drop_register(base, left);
                    self.exec_drop_register(base, right);
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), r) };
                    return Ok(());
                }
            }
            (VmLayoutKind::StrRef, VmLayoutKind::String) => {
                let a_ref = unsafe { *left_ptr.cast::<VmStrRef>() };
                let a = unsafe { a_ref.as_str() };
                let b = unsafe { (*right_ptr.cast::<VmString>()).as_str() };
                let res = match operator {
                    BinaryOp::Equal => Some(a == b),
                    BinaryOp::NotEqual => Some(a != b),
                    BinaryOp::Less => Some(a < b),
                    BinaryOp::LessEqual => Some(a <= b),
                    BinaryOp::Greater => Some(a > b),
                    BinaryOp::GreaterEqual => Some(a >= b),
                    _ => None,
                };
                if let Some(r) = res {
                    self.exec_drop_register(base, left);
                    self.exec_drop_register(base, right);
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), r) };
                    return Ok(());
                }
            }
            (VmLayoutKind::String, VmLayoutKind::String) => {
                let flags = base.cast::<u64>();
                match operator {
                    BinaryOp::Add => {
                        let mut a = unsafe { ptr::read(left_ptr.cast::<VmString>()) };
                        if left.drop_bit_len > 0 {
                            unsafe {
                                raw_ops::bits_clear_range(
                                    flags,
                                    left.drop_bit_start,
                                    left.drop_bit_len,
                                );
                            }
                        }
                        let b = unsafe { &*right_ptr.cast::<VmString>() };
                        a.push_str(b.as_str());
                        self.exec_drop_register(base, right);
                        unsafe {
                            ptr::write(dst_ptr.cast::<VmString>(), a);
                            self.mark_slot_init(base, dst);
                        }
                        return Ok(());
                    }
                    BinaryOp::Equal
                    | BinaryOp::NotEqual
                    | BinaryOp::Less
                    | BinaryOp::LessEqual
                    | BinaryOp::Greater
                    | BinaryOp::GreaterEqual => {
                        let a = unsafe { &*left_ptr.cast::<VmString>() };
                        let b = unsafe { &*right_ptr.cast::<VmString>() };
                        let r = match operator {
                            BinaryOp::Equal => a == b,
                            BinaryOp::NotEqual => a != b,
                            BinaryOp::Less => a < b,
                            BinaryOp::LessEqual => a <= b,
                            BinaryOp::Greater => a > b,
                            BinaryOp::GreaterEqual => a >= b,
                            _ => unreachable!(),
                        };
                        self.exec_drop_register(base, left);
                        self.exec_drop_register(base, right);
                        unsafe { ptr::write(dst_ptr.cast::<bool>(), r) };
                        return Ok(());
                    }
                    _ => {}
                }
            }
            _ => {}
        }

        // General trait / Value binary fallback.
        // For borrowed operands (`&T`), wrap stack targets in a `ReferenceTarget::Storage`
        // so `test_comparison` / `context_call::project` can project nested Option/Result/Tuple/Array/Vec fields.
        let flags = base.cast::<u64>();
        let mut ref_slots_to_drop: Vec<SlotRef> = Vec::new();
        let lhs = self.binary_operand_to_value(base, flags, left, &mut ref_slots_to_drop, span)?;
        let rhs = self.binary_operand_to_value(base, flags, right, &mut ref_slots_to_drop, span)?;
        let out_res = self.binary_value(lhs, operator, rhs, span);
        for slot in ref_slots_to_drop {
            self.exec_drop_register(base, slot);
        }
        let out = out_res?;
        unsafe {
            bridge::value_to_slot(out, dst_ptr, dst.layout_id, self.linked)
                .map_err(|msg| BytecodeError::new(msg, span))?;
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    fn binary_operand_to_value(
        &self,
        base: *mut u8,
        flags: *mut u64,
        slot: SlotRef,
        ref_slots_to_drop: &mut Vec<SlotRef>,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let ptr = unsafe { base.add(slot.byte_offset as usize) };
        if let VmLayoutKind::VmRef { inner, .. } = self.layouts().get(slot.layout_id).kind {
            let vm_ref = unsafe { ptr::read(ptr.cast::<VmRef>()) };
            ref_slots_to_drop.push(slot);
            if let Some(guard) = unsafe { vm_ref.dynamic_guard() } {
                let eff_ref = if guard.reference.mutable != vm_ref.is_mutable() {
                    Rc::new(
                        guard
                            .reference
                            .reborrow(vm_ref.is_mutable())
                            .map_err(|msg| BytecodeError::new(msg, span))?,
                    )
                } else {
                    Rc::clone(&guard.reference)
                };
                return Ok(Value::from_reference(eff_ref));
            }
            let val = unsafe {
                bridge::slot_to_value_mode(
                    vm_ref.target.as_ptr(),
                    inner,
                    SlotReadMode::Snapshot,
                    self.linked,
                )
                .map_err(|msg| BytecodeError::new(msg, span))?
            };
            let tmp_slot = Rc::new(RefCell::new(StorageSlot::uninitialized(false)));
            tmp_slot.borrow_mut().initialize(val);
            return Ok(Value::from_reference(Rc::new(ReferenceValue::new_storage(
                tmp_slot, false,
            ))));
        }
        let val = unsafe {
            bridge::slot_to_value_mode(ptr, slot.layout_id, SlotReadMode::Move, self.linked)
                .map_err(|msg| BytecodeError::new(msg, span))?
        };
        if slot.drop_bit_len > 0 {
            unsafe { raw_ops::bits_clear_range(flags, slot.drop_bit_start, slot.drop_bit_len) };
        }
        Ok(val)
    }

    pub(super) fn exec_into_iterator(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        src: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let layouts = self.layouts();
        let flags = base.cast::<u64>();
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        let dst_is_cursor = matches!(
            layouts.get(dst.layout_id).kind,
            VmLayoutKind::VmCursor { .. }
        );

        if dst_is_cursor {
            match &layouts.get(src.layout_id).kind {
                VmLayoutKind::SliceRef {
                    mutable, stride, ..
                } => {
                    let mutable = *mutable;
                    let stride = *stride as usize;
                    let slice = unsafe { ptr::read(src_ptr.cast::<VmSliceRef>()) };
                    if src.drop_bit_len > 0 {
                        unsafe {
                            raw_ops::bits_clear_range(flags, src.drop_bit_start, src.drop_bit_len);
                        }
                    }
                    unsafe {
                        ptr::write(
                            dst_ptr.cast::<crate::image::containers::VmCursor>(),
                            crate::image::containers::VmCursor::new(
                                crate::image::containers::VmCursorState::SliceBorrow {
                                    slice,
                                    stride,
                                    index: 0,
                                    mutable,
                                },
                            ),
                        );
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                }
                VmLayoutKind::VmCursor { .. } => {
                    // Already a raw VM cursor (`string::split`, `v.iter()`, etc.): move 8 bytes directly!
                    let cursor =
                        unsafe { ptr::read(src_ptr.cast::<crate::image::containers::VmCursor>()) };
                    if src.drop_bit_len > 0 {
                        unsafe {
                            raw_ops::bits_clear_range(flags, src.drop_bit_start, src.drop_bit_len);
                        }
                    }
                    unsafe {
                        ptr::write(dst_ptr.cast::<crate::image::containers::VmCursor>(), cursor);
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                }
                VmLayoutKind::VmCollection { kind, .. } => {
                    let kind = *kind;
                    let col = unsafe {
                        ptr::read(src_ptr.cast::<crate::image::containers::VmCollection>())
                    };
                    if src.drop_bit_len > 0 {
                        unsafe {
                            raw_ops::bits_clear_range(flags, src.drop_bit_start, src.drop_bit_len);
                        }
                    }
                    col.cell()
                        .check_structural_mutation()
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                    let state = match kind {
                        crate::image::containers::VmCollectionKind::VecDeque => {
                            crate::image::containers::VmCursorState::DequeOwned { cell: col.0 }
                        }
                        crate::image::containers::VmCollectionKind::BTreeMap
                        | crate::image::containers::VmCollectionKind::BTreeSet => {
                            crate::image::containers::VmCursorState::OrderedOwned {
                                cell: col.0,
                                chunk_idx: 0,
                                elem_idx: 0,
                            }
                        }
                        _ => crate::image::containers::VmCursorState::SeqOwned {
                            cell: col.0,
                            index: 0,
                        },
                    };
                    unsafe {
                        ptr::write(
                            dst_ptr.cast::<crate::image::containers::VmCursor>(),
                            crate::image::containers::VmCursor::new(state),
                        );
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                }
                _ => {}
            }
        }

        let source = unsafe {
            bridge::slot_to_value_mode(src_ptr, src.layout_id, SlotReadMode::Move, self.linked)
                .map_err(|msg| BytecodeError::new(msg, span))?
        };
        if src.drop_bit_len > 0 {
            unsafe { raw_ops::bits_clear_range(flags, src.drop_bit_start, src.drop_bit_len) };
        }
        match rils_execution::iteration::into_iterator_with_context(
            source,
            &self.linked.native_context,
        )
        .map_err(|msg| BytecodeError::new(msg, span))?
        {
            rils_execution::iteration::IntoIteratorResult::Ready(iterator) => {
                unsafe {
                    bridge::value_to_slot(iterator, dst_ptr, dst.layout_id, self.linked)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            rils_execution::iteration::IntoIteratorResult::UserDefined(value) => {
                let methods = self.iterator_methods(&value).ok_or_else(|| {
                    BytecodeError::new(
                        format!("{} does not implement IntoIterator", value.type_name()),
                        span,
                    )
                })?;
                let function = methods.into_iter.ok_or_else(|| {
                    BytecodeError::new(
                        format!("{} has no IntoIterator method", value.type_name()),
                        span,
                    )
                })?;
                self.push_script_call(
                    function,
                    vec![value],
                    ReturnAction::IntoIterator { dst },
                    span,
                )
            }
        }
    }

    #[inline(never)]
    pub(super) fn exec_iterator_next(
        &mut self,
        base: *mut u8,
        data: super::vm_op::IterNextData,
        some_target: u32,
        none_target: u32,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let iter = data.iter;
        let dst = data.dst;
        let iter_ptr = unsafe { base.add(iter.byte_offset as usize) };
        if data.is_cursor {
            let cursor = unsafe { &mut *iter_ptr.cast::<crate::image::containers::VmCursor>() };
            if matches!(cursor.0, crate::image::containers::VmCursorState::Lazy(_)) {
                let has_item = unsafe {
                    self.advance_cursor_into_slot(
                        cursor,
                        base.add(dst.byte_offset as usize),
                        dst.layout_id,
                        span,
                    )?
                };
                if has_item {
                    unsafe { self.mark_slot_init(base, dst) };
                    self.frame_mut().pc = some_target;
                } else {
                    self.frame_mut().pc = none_target;
                }
                return Ok(());
            }
            if !matches!(
                cursor.0,
                crate::image::containers::VmCursorState::Dynamic(_)
            ) {
                let has_item = unsafe {
                    cursor.next_into_slot(
                        base.add(dst.byte_offset as usize),
                        dst.layout_id,
                        self.linked,
                    )
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                if has_item {
                    if dst.drop_bit_len > 0 {
                        unsafe {
                            raw_ops::bits_set_range(
                                base.cast::<u64>(),
                                dst.drop_bit_start,
                                dst.drop_bit_len,
                            );
                        }
                    }
                    self.frame_mut().pc = some_target;
                } else {
                    self.frame_mut().pc = none_target;
                }
                return Ok(());
            }
            if let crate::image::containers::VmCursorState::Dynamic(iter_val) = &mut cursor.0
                && let Value::Native(object) = iter_val.as_ref()
                && let Ok(script_iter) = object.with::<BytecodeIteratorValue, _>(Clone::clone)
            {
                let reference = Value::from_reference(Rc::new(ReferenceValue::new_storage(
                    script_iter.storage.clone(),
                    true,
                )));
                return self.push_script_call(
                    script_iter.next_function,
                    vec![reference],
                    ReturnAction::IteratorNext {
                        dst,
                        some_target,
                        none_target,
                    },
                    span,
                );
            }
            let has_item = unsafe {
                self.advance_cursor_into_slot(
                    cursor,
                    base.add(dst.byte_offset as usize),
                    dst.layout_id,
                    span,
                )?
            };
            if has_item {
                unsafe { self.mark_slot_init(base, dst) };
                self.frame_mut().pc = some_target;
            } else {
                self.frame_mut().pc = none_target;
            }
            return Ok(());
        }

        let iter_val = unsafe { &mut *iter_ptr.cast::<Value>() };
        let script_iterator = match iter_val {
            Value::Native(object) => object.with::<BytecodeIteratorValue, _>(Clone::clone).ok(),
            _ => None,
        };
        if let Some(script_iter) = script_iterator {
            let reference = Value::from_reference(Rc::new(ReferenceValue::new_storage(
                script_iter.storage.clone(),
                true,
            )));
            return self.push_script_call(
                script_iter.next_function,
                vec![reference],
                ReturnAction::IteratorNext {
                    dst,
                    some_target,
                    none_target,
                },
                span,
            );
        }
        let item = rils_execution::iteration::next_builtin(iter_val)
            .ok_or_else(|| {
                BytecodeError::new(format!("{} is not an iterator", iter_val.type_name()), span)
            })?
            .map_err(|msg| BytecodeError::new(msg, span))?;
        if let Some(item) = item {
            unsafe {
                bridge::value_to_slot(
                    item,
                    base.add(dst.byte_offset as usize),
                    dst.layout_id,
                    self.linked,
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                self.mark_slot_init(base, dst);
            }
            self.frame_mut().pc = some_target;
        } else {
            self.frame_mut().pc = none_target;
        }
        Ok(())
    }

    fn binary_value(
        &mut self,
        left: Value,
        operator: BinaryOp,
        right: Value,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let numeric = Type::of_value(&left)
            .is_some_and(|ty| ty.is_numeric() && Type::of_value(&right).as_ref() == Some(&ty));
        if !numeric
            && let Some((trait_name, method)) = rils_builtins::binary_operator_contract(operator)
            && let Some(rhs) = Type::of_value(&right)
        {
            let trait_instance = Type::Named {
                name: trait_name.into(),
                arguments: vec![rhs],
            };
            return self
                .invoke_owned_trait(left, &trait_instance, method, vec![right], span)?
                .ok_or_else(|| {
                    BytecodeError::new(
                        format!("no applicable `{trait_instance}` implementation"),
                        span,
                    )
                });
        }
        if numeric || rils_builtins::comparison_contract(operator).is_none() {
            return binary(left, operator, right, span);
        }
        let declarations = Rc::clone(&self.linked.native_context);
        let result = crate::runtime_builtins::test_comparison(
            &left,
            operator,
            &right,
            &declarations,
            &mut |receiver, trait_name, method, arguments| {
                self.invoke_context_trait(receiver, trait_name, method, arguments, span)
            },
        )
        .map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                BytecodeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })?;
        Ok(Value::from(rils_execution::value::native_bool(result)))
    }

    fn callback_function(
        &self,
        implementation: &BytecodeTraitImplementation,
        method: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Option<usize>, BytecodeError> {
        if let Some(function) = implementation.methods.get(method) {
            return Ok(Some(*function));
        }
        let mut matches = implementation
            .generic_methods
            .iter()
            .filter(|(name, function)| {
                let callee = &self.linked.module.functions[*function];
                name == method
                    && callee.parameter_count == arguments.len() + 1
                    && callee
                        .parameter_types
                        .iter()
                        .skip(1)
                        .zip(arguments)
                        .all(|(ty, value)| ty.accepts(value))
            });
        let first = matches.next().map(|(_, function)| *function);
        if matches.next().is_some() {
            return Err(BytecodeError::new("ambiguous generic trait callback", span));
        }
        if first.is_none()
            && implementation
                .generic_methods
                .iter()
                .any(|(name, _)| name == method)
        {
            return Err(BytecodeError::new(
                "no compiled generic trait callback matches the arguments",
                span,
            ));
        }
        Ok(first)
    }

    fn invoke_owned_trait(
        &mut self,
        receiver: Value,
        trait_type: &Type,
        method: &str,
        mut arguments: Vec<Value>,
        span: Span,
    ) -> Result<Option<Value>, BytecodeError> {
        let Some(ty) = Type::of_value(&receiver) else {
            return Ok(None);
        };
        let function = if self.linked.module.trait_implementations.is_empty() {
            None
        } else {
            let trait_name = trait_type.to_string();
            let target = match &ty {
                Type::Named { name, .. } => name.clone(),
                ty => ty.to_string(),
            };
            let ty_text = ty.to_string();
            let implementation =
                self.linked
                    .module
                    .trait_implementations
                    .iter()
                    .find(|implementation| {
                        (implementation.target == ty_text || implementation.target == target)
                            && crate::runtime_builtins::same_trait(
                                &implementation.trait_name,
                                &trait_name,
                            )
                    });
            match implementation {
                Some(implementation) => {
                    self.callback_function(implementation, method, &arguments, span)?
                }
                None => None,
            }
        };
        if function.is_none()
            && let Some(symbol) =
                crate::runtime_builtins::native_owned_trait_symbol(&ty, trait_type, method)
        {
            arguments.insert(0, receiver);
            let target =
                crate::runtime_builtins::LinkedNative::resolve(symbol).ok_or_else(|| {
                    BytecodeError::new(format!("native method `{symbol}` is unavailable"), span)
                })?;
            return self.invoke_native(&target, arguments, None, span).map(Some);
        }
        let Some(function) = function else {
            return Ok(None);
        };
        arguments.insert(0, receiver);
        self.invoke_reentrant_value(function, arguments, &[], span)
            .map(Some)
    }

    pub(in crate::image) fn invoke_context_trait(
        &mut self,
        receiver: &Value,
        trait_type: &Type,
        method: &str,
        mut arguments: Vec<Value>,
        span: Span,
    ) -> Result<Option<Value>, BytecodeError> {
        if self.linked.module.trait_implementations.is_empty() {
            return Ok(None);
        }
        let Some(ty) = rils_execution::runtime_type::receiver_type(receiver) else {
            return Ok(None);
        };
        let target = match &ty {
            Type::Named { name, .. } => name.clone(),
            ty => ty.to_string(),
        };
        let ty_text = ty.to_string();
        let trait_name = trait_type.to_string();
        let implementation =
            self.linked
                .module
                .trait_implementations
                .iter()
                .find(|implementation| {
                    (implementation.target == ty_text || implementation.target == target)
                        && crate::runtime_builtins::same_trait(
                            &implementation.trait_name,
                            &trait_name,
                        )
                });
        let function = match implementation {
            Some(implementation) => {
                self.callback_function(implementation, method, &arguments, span)?
            }
            None => None,
        };
        let Some(function) = function else {
            return Ok(None);
        };
        arguments.insert(
            0,
            crate::runtime_builtins::receiver_reference(receiver)
                .map_err(|msg| BytecodeError::new(msg, span))?,
        );
        self.invoke_reentrant_value(function, arguments, &[], span)
            .map(Some)
    }

    pub(in crate::image) fn invoke_owned_context_trait(
        &mut self,
        receiver: Value,
        trait_type: &Type,
        method: &str,
        mut arguments: Vec<Value>,
        span: Span,
    ) -> Result<Option<Value>, BytecodeError> {
        let Some(ty) = Type::of_value(&receiver) else {
            return Ok(None);
        };
        let target = match &ty {
            Type::Named { name, .. } => name.clone(),
            ty => ty.to_string(),
        };
        let ty_text = ty.to_string();
        let trait_name = trait_type.to_string();
        if arguments.is_empty()
            && method == "into_iter"
            && crate::runtime_builtins::same_trait(&trait_name, "core::iter::IntoIterator")
            && let Some(methods) = self
                .linked
                .module
                .iterators
                .get(&ty_text)
                .or_else(|| self.linked.module.iterators.get(&target))
        {
            if let Some(into_iter_fn) = methods.into_iter {
                return self
                    .invoke_reentrant_value(into_iter_fn, vec![receiver], &[], span)
                    .map(Some);
            }
            if methods.next.is_some() {
                return Ok(Some(receiver));
            }
        }
        let implementation =
            self.linked
                .module
                .trait_implementations
                .iter()
                .find(|implementation| {
                    (implementation.target == ty_text || implementation.target == target)
                        && crate::runtime_builtins::same_trait(
                            &implementation.trait_name,
                            &trait_name,
                        )
                });
        let function = match implementation {
            Some(implementation) => {
                self.callback_function(implementation, method, &arguments, span)?
            }
            None => None,
        };
        let Some(function) = function else {
            return Ok(None);
        };
        arguments.insert(0, receiver);
        self.invoke_reentrant_value(function, arguments, &[], span)
            .map(Some)
    }

    fn invoke_import(
        &mut self,
        import: usize,
        arguments: Vec<Value>,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        if let Some((symbol, mut services)) = self.linked.imports[import].context.clone() {
            services.formatter = self.linked.host_value_formatter.clone();
            let context = Rc::clone(&self.linked.native_context);
            crate::runtime_builtins::call_native_context_symbol_with_services(
                symbol,
                &arguments,
                &context,
                services,
                &mut |receiver, trait_name, method, arguments| {
                    self.invoke_context_trait(receiver, trait_name, method, arguments, span)
                },
            )
            .ok_or_else(|| {
                BytecodeError::new(format!("native entry `{symbol}` is unavailable"), span)
            })?
            .map_err(|error| match error {
                crate::runtime_builtins::NativeCallError::Bridge(message) => {
                    BytecodeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            })
        } else {
            match &self.linked.imports[import].kind {
                crate::image::host::HostBindingKind::DynamicValue(func) => {
                    func(arguments).map_err(|msg| BytecodeError::new(msg, span))
                }
                crate::image::host::HostBindingKind::TypedRaw(_) => unreachable!(
                    "TypedRaw host bindings are dispatched directly by exec_call_import_raw"
                ),
            }
        }
    }

    fn invoke_native(
        &mut self,
        target: &crate::runtime_builtins::LinkedNative<BytecodeError>,
        arguments: Vec<Value>,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let declarations = Rc::clone(&self.linked.native_context);
        let services = crate::runtime_builtins::NativeServices {
            output: None,
            error_output: None,
            formatter: self.linked.host_value_formatter.clone(),
        };
        target
            .call(
                arguments,
                &declarations,
                expected,
                services,
                &mut NativeCallbacks { vm: self, span },
            )
            .map_err(|error| match error {
                crate::runtime_builtins::NativeCallError::Bridge(message) => {
                    BytecodeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            })
    }

    pub(in crate::image) fn format_value(
        &mut self,
        value: &Value,
        spec: &FormatSpec,
        span: Span,
    ) -> Result<String, BytecodeError> {
        if let Some(formatter) = &self.linked.host_value_formatter
            && let Some(rendered) = crate::formatting::format_host(value, spec, formatter.as_ref())
                .map_err(|msg| BytecodeError::new(msg, span))?
        {
            return Ok(rendered);
        }
        let rendered = crate::formatting::format_script(
            value,
            spec,
            &mut |receiver, trait_name, method, arguments| {
                self.invoke_context_trait(receiver, trait_name, method, arguments, span)
            },
        )
        .map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                BytecodeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })?;
        match rendered {
            Some(rendered) => Ok(rendered),
            None => crate::formatting::format_value(value, spec)
                .map_err(|msg| BytecodeError::new(msg, span)),
        }
    }
}

struct NativeCallbacks<'vm, 'linked> {
    vm: &'vm mut VirtualMachine<'linked>,
    span: Span,
}

impl crate::runtime_builtins::NativeCallbacks<BytecodeError> for NativeCallbacks<'_, '_> {
    fn invoke(&mut self, function: &Value, args: Vec<Value>) -> Result<Value, BytecodeError> {
        self.vm.invoke_native_callback(function, args, self.span)
    }

    fn invoke_trait(
        &mut self,
        receiver: &Value,
        trait_type: &Type,
        method: &str,
        args: Vec<Value>,
    ) -> Result<Option<Value>, BytecodeError> {
        self.vm
            .invoke_context_trait(receiver, trait_type, method, args, self.span)
    }
}
