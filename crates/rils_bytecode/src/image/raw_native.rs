//! Link-time static raw-slot native stdlib plans and zero-`Value` dispatch.
//!
//! All plan resolution queries `rils_builtins` as the single source of truth for
//! symbol ownership and signatures, falling back to the `Value` bridge for any
//! unspecialized symbol.

use std::{any::Any, ptr, rc::Rc};

use rils_execution::value::Value;
use rils_native::{
    LayoutId, RawLayoutView, RawNativeError, RawNativeFn, RawSlot, RawVecElemReader,
    RawVecElemWriter, RawVmContext,
};

use super::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
    borrow::{VmRef, VmRefKind, VmStrRef},
    bridge::{self, SlotReadMode},
    containers::{
        RawCollectionCell, RawCollectionData, VmCollection, VmCollectionKind, raw_buf::RawBuf,
    },
    raw_ops,
    vm_op::{DirectLocalBorrow, SlotRef},
};

pub(in crate::image) mod collections;
mod cursor;
mod float;
mod maps;
mod numeric;
mod option_result;
mod slice;
mod str_slice;
mod string;

/// Link-time specialized native call plan stored in [`super::vm_op::CompiledFunction`].
#[allow(dead_code)]
pub(in crate::image) enum RawNativePlan {
    /// Tier 1 typed integer and Copy-primitive raw stubs.
    Numeric(numeric::NumericPlan),
    /// Tier 1 typed floating-point (`f32`/`f64`) raw stubs.
    Float(float::FloatPlan),
    /// Tier 1 typed `String` raw stubs.
    String(string::StringPlan),
    /// Tier 1 typed `&str` (`VmStrRef`) raw stubs.
    StrSlice(str_slice::StrSlicePlan),
    /// Tier 1/2 typed `&[T]` (`VmSliceRef`) raw stubs.
    Slice(slice::SlicePlan),
    /// Tier 2/3 link-time specialized `Option<T>` and `Result<T, E>` plans.
    OptionResult(option_result::OptionResultPlan),
    /// Tier 2 raw string iterators and cursor `.next()` plans.
    Cursor(cursor::CursorPlan),
    /// Tier 2 raw `Vec<T>`, `VecDeque<T>`, and `BinaryHeap<T>` plans.
    SeqCollection(collections::SeqCollectionPlan),
    /// Tier 2 raw `HashMap<K, V>`, `HashSet<T>`, `BTreeMap<K, V>`, and `BTreeSet<T>` plans.
    MapSet(maps::MapSetPlan),
    /// Direct [`RawNativeFn`] entry point receiving [`RawVmContext`] and [`RawSlot`]s.
    DirectFn {
        func: RawNativeFn,
        ref_param_mask: u64,
    },
}

impl RawNativePlan {
    /// Returns `true` if this plan never invokes re-entrant Rils callbacks or pushes VM frames.
    #[inline]
    pub(in crate::image) fn is_non_reentrant(&self) -> bool {
        match self {
            Self::Numeric(_) | Self::Float(_) | Self::String(_) | Self::StrSlice(_) => true,
            Self::Slice(plan) => match plan {
                slice::SlicePlan::Len
                | slice::SlicePlan::IsEmpty
                | slice::SlicePlan::Iter { .. }
                | slice::SlicePlan::ArrayIter { .. } => true,
                slice::SlicePlan::Contains { eq, .. } | slice::SlicePlan::Eq { eq, .. } => {
                    eq.is_builtin()
                }
            },
            Self::OptionResult(plan) => matches!(
                plan,
                option_result::OptionResultPlan::OptionDefault
                    | option_result::OptionResultPlan::OptionIsSome { .. }
                    | option_result::OptionResultPlan::OptionIsNone { .. }
                    | option_result::OptionResultPlan::OptionUnwrap { .. }
                    | option_result::OptionResultPlan::OptionExpect { .. }
                    | option_result::OptionResultPlan::OptionUnwrapOr { .. }
                    | option_result::OptionResultPlan::OptionTake { .. }
                    | option_result::OptionResultPlan::OptionReplace { .. }
                    | option_result::OptionResultPlan::OptionOr
                    | option_result::OptionResultPlan::OptionXor
                    | option_result::OptionResultPlan::ResultIsOk { .. }
                    | option_result::OptionResultPlan::ResultIsErr { .. }
                    | option_result::OptionResultPlan::ResultOk { .. }
                    | option_result::OptionResultPlan::ResultErr { .. }
                    | option_result::OptionResultPlan::ResultUnwrapOr { .. }
            ),
            Self::Cursor(plan) => !matches!(
                plan,
                cursor::CursorPlan::Next {
                    may_be_lazy: true,
                    ..
                }
            ),
            Self::SeqCollection(plan) => plan.is_non_reentrant(),
            Self::MapSet(plan) => plan.is_non_reentrant(),
            Self::DirectFn { .. } => false,
        }
    }

    /// Returns `true` if `args[0]` is a non-escaping `VmRef` receiver that can be fused directly
    /// from an ephemeral `BorrowLocalFast` without allocating a `VmRef` or toggling `BorrowHeader`.
    #[inline]
    pub(in crate::image) fn supports_direct_arg0(&self) -> bool {
        match self {
            Self::Cursor(cursor::CursorPlan::Next { .. }) => true,
            Self::SeqCollection(plan) => plan.supports_direct_arg0(),
            Self::MapSet(plan) => plan.supports_direct_arg0(),
            _ => false,
        }
    }

    /// Returns `true` if `args[1]` is a non-escaping `VmRef` key/other arg that can be fused
    /// directly from an ephemeral `BorrowLocalFast`.
    #[inline]
    pub(in crate::image) fn supports_direct_arg1(&self) -> bool {
        match self {
            Self::SeqCollection(plan) => plan.supports_direct_arg1(),
            Self::MapSet(plan) => plan.supports_direct_arg1(),
            _ => false,
        }
    }

    /// Returns `true` if this plan is `core::str::str::len`.
    #[inline]
    pub(in crate::image) fn is_str_slice_len(&self) -> bool {
        matches!(self, Self::StrSlice(str_slice::StrSlicePlan::Len))
    }

    /// Returns `Some((item_offset, item_size))` if this plan is `Option::unwrap_or`.
    #[inline]
    pub(in crate::image) fn option_unwrap_or_info(&self) -> Option<(u32, u32)> {
        match self {
            Self::OptionResult(option_result::OptionResultPlan::OptionUnwrapOr {
                item_offset,
                item_size,
            }) => Some((*item_offset, *item_size)),
            _ => None,
        }
    }
}

/// Attempts to resolve a `CallNative` call site into a zero-`Value` [`RawNativePlan`].
///
/// Returns `None` for symbols that should continue through the general `Value` bridge.
pub(in crate::image) fn link_call_site(
    symbol: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<RawNativePlan> {
    if let Some(plan) = numeric::link_numeric(symbol, dst, args, layouts, fallback_import) {
        return Some(RawNativePlan::Numeric(plan));
    }
    if let Some((intrinsic, None)) = rils_builtins::intrinsic_by_symbol(symbol)
        && let Some(plan) = float::link_float(intrinsic.name, dst, args, layouts, fallback_import)
    {
        return Some(RawNativePlan::Float(plan));
    }
    if let Some((owner, member)) = rils_builtins::native_member_owner(symbol) {
        let owner_name = owner.path.rsplit("::").next().unwrap_or(owner.path);
        if let Some(plan) =
            float::link_float_member(owner_name, member.name, dst, args, layouts, fallback_import)
        {
            return Some(RawNativePlan::Float(plan));
        }
        if let Some(plan) =
            string::link_string(owner_name, member.name, dst, args, layouts, fallback_import)
        {
            return Some(RawNativePlan::String(plan));
        }
        if let Some(plan) = str_slice::link_str_slice(owner_name, member.name, dst, args, layouts) {
            return Some(RawNativePlan::StrSlice(plan));
        }
        if let Some(plan) = slice::link_slice(
            owner_name,
            member.name,
            dst,
            args,
            layouts,
            module,
            fallback_import,
        ) {
            return Some(RawNativePlan::Slice(plan));
        }
        if let Some(plan) = cursor::link_cursor(
            owner_name,
            member.name,
            dst,
            args,
            layouts,
            module,
            fallback_import,
        ) {
            return Some(RawNativePlan::Cursor(plan));
        }
        if let Some(plan) = option_result::link_option_result(
            owner_name,
            member.name,
            dst,
            args,
            layouts,
            fallback_import,
        ) {
            return Some(RawNativePlan::OptionResult(plan));
        }
        if let Some(plan) = collections::link_seq_collection(
            owner_name,
            member.name,
            dst,
            args,
            layouts,
            module,
            fallback_import,
        ) {
            return Some(RawNativePlan::SeqCollection(plan));
        }
        if let Some(plan) = maps::link_map_set(
            owner_name,
            member.name,
            dst,
            args,
            layouts,
            module,
            fallback_import,
        ) {
            return Some(RawNativePlan::MapSet(plan));
        }
    }
    None
}

/// Lightweight [`RawVmContext`] adapter exposing active [`VirtualMachine`] services
/// to [`RawNativeFn`] stubs and re-entrant callbacks.
pub(in crate::image) struct VmRawContext<'vm, 'linked> {
    pub(in crate::image) vm: &'vm mut VirtualMachine<'linked>,
    pub(in crate::image) span: Span,
}

impl RawVmContext for VmRawContext<'_, '_> {
    fn layout_view(&self, id: LayoutId) -> RawLayoutView {
        let layout = self.vm.layouts().get(id);
        RawLayoutView {
            size: layout.size,
            align: layout.align,
            is_copy: layout.is_copy(),
            needs_drop: layout.needs_drop(),
            contains_refs: layout.contains_refs(),
        }
    }

    unsafe fn deref_vm_ref(&self, ref_ptr: *const u8) -> Option<*mut u8> {
        let vm_ref = unsafe { ptr::read(ref_ptr.cast::<VmRef>()) };
        match vm_ref.kind() {
            VmRefKind::Stack(_) | VmRefKind::HeapTemp(_) | VmRefKind::Container(_) => {
                Some(vm_ref.target.as_ptr())
            }
            VmRefKind::Dynamic(_) => None,
        }
    }

    unsafe fn check_ref_escape(
        &self,
        value_ptr: *const u8,
        value_layout: LayoutId,
        target_ref_ptr: *const u8,
    ) -> Result<(), RawNativeError> {
        let vm_ref = unsafe { ptr::read(target_ref_ptr.cast::<VmRef>()) };
        let target_depth = unsafe { vm_ref.frame_depth() };
        unsafe {
            raw_ops::check_no_ref_escape(value_ptr, value_layout, target_depth, self.vm.layouts())
        }
        .map_err(RawNativeError::from)
    }

    unsafe fn call_fn_reentrant(
        &mut self,
        fn_id: u32,
        args: &[RawSlot],
        ret: *mut u8,
        _ret_layout: LayoutId,
    ) -> Result<(), RawNativeError> {
        let mut raw_args: [(*const u8, LayoutId); 8] = [(ptr::null(), LayoutId(0)); 8];
        let mut overflow = Vec::new();
        let slice: &[(*const u8, LayoutId)] = if args.len() <= raw_args.len() {
            for (i, slot) in args.iter().enumerate() {
                raw_args[i] = (slot.ptr as *const u8, slot.layout_id);
            }
            &raw_args[..args.len()]
        } else {
            overflow.extend(args.iter().map(|s| (s.ptr as *const u8, s.layout_id)));
            &overflow
        };
        unsafe {
            self.vm
                .call_fn_raw(fn_id as usize, slice, &[], ret, self.span)
        }
        .map_err(|err| RawNativeError::new(err.message))
    }

    unsafe fn call_callable_reentrant(
        &mut self,
        callable_ptr: *const u8,
        args: &[RawSlot],
        ret: *mut u8,
        _ret_layout: LayoutId,
    ) -> Result<(), RawNativeError> {
        let mut raw_args: [(*const u8, LayoutId); 8] = [(ptr::null(), LayoutId(0)); 8];
        let mut overflow = Vec::new();
        let slice: &[(*const u8, LayoutId)] = if args.len() <= raw_args.len() {
            for (i, slot) in args.iter().enumerate() {
                raw_args[i] = (slot.ptr as *const u8, slot.layout_id);
            }
            &raw_args[..args.len()]
        } else {
            overflow.extend(args.iter().map(|s| (s.ptr as *const u8, s.layout_id)));
            &overflow
        };
        unsafe {
            self.vm
                .call_callable_raw(callable_ptr, slice, ret, self.span)
        }
        .map_err(|err| RawNativeError::new(err.message))
    }

    fn write_output(&self, text: &str, newline: bool) -> Result<(), RawNativeError> {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let res = if newline {
            writeln!(out, "{text}")
        } else {
            write!(out, "{text}")
        };
        res.map_err(|err| RawNativeError::new(err.to_string()))
    }

    unsafe fn format_value(
        &mut self,
        value_ptr: *const u8,
        layout: LayoutId,
        spec: &rils_frontend::format::FormatSpec,
    ) -> Result<String, RawNativeError> {
        let value = unsafe {
            bridge::slot_to_value_mode(value_ptr, layout, SlotReadMode::Snapshot, self.vm.linked)
        }
        .map_err(RawNativeError::from)?;
        self.vm
            .format_value(&value, spec, self.span)
            .map_err(|err| RawNativeError::new(err.message))
    }

    fn option_layout(&self, id: LayoutId) -> Option<(LayoutId, u32)> {
        match self.vm.layouts().get(id).kind {
            VmLayoutKind::Option { item, item_offset } => Some((item, item_offset)),
            _ => None,
        }
    }

    fn result_layout(&self, id: LayoutId) -> Option<(LayoutId, LayoutId, u32)> {
        match self.vm.layouts().get(id).kind {
            VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } => Some((ok, err, payload_offset)),
            _ => None,
        }
    }

    fn tuple_field_layout(&self, id: LayoutId, index: usize) -> Option<(LayoutId, u32)> {
        match &self.vm.layouts().get(id).kind {
            VmLayoutKind::Tuple { fields, .. } => {
                fields.get(index).map(|f| (f.layout_id, f.offset))
            }
            _ => None,
        }
    }

    fn record_field_count(&self, id: LayoutId) -> Option<usize> {
        match &self.vm.layouts().get(id).kind {
            VmLayoutKind::Record { fields, .. } => Some(fields.len()),
            _ => None,
        }
    }

    fn record_field_layout(&self, id: LayoutId, name: &str) -> Option<(LayoutId, u32)> {
        match &self.vm.layouts().get(id).kind {
            VmLayoutKind::Record { fields, .. } => fields
                .iter()
                .find(|field| field.name == name)
                .map(|field| (field.layout_id, field.offset)),
            _ => None,
        }
    }

    fn array_layout(&self, id: LayoutId) -> Option<(LayoutId, usize, u32)> {
        match self.vm.layouts().get(id).kind {
            VmLayoutKind::Array {
                item,
                length,
                stride,
                ..
            } => Some((item, length, stride)),
            _ => None,
        }
    }

    fn vec_elem_layout(&self, id: LayoutId) -> Option<LayoutId> {
        match self.vm.layouts().get(id).kind {
            VmLayoutKind::VmCollection {
                kind: VmCollectionKind::Vec,
                entry_layout: Some(elem),
                ..
            } => Some(elem),
            _ => None,
        }
    }

    fn ref_inner_layout(&self, id: LayoutId) -> Option<LayoutId> {
        match self.vm.layouts().get(id).kind {
            VmLayoutKind::VmRef { inner, .. } => Some(inner),
            _ => None,
        }
    }

    unsafe fn write_str_ref_slot(
        &self,
        text: &str,
        dst: *mut u8,
        id: LayoutId,
    ) -> Result<(), RawNativeError> {
        if !matches!(self.vm.layouts().get(id).kind, VmLayoutKind::StrRef) {
            return Err(RawNativeError::from("layout mismatch: expected &str"));
        }
        unsafe {
            ptr::write(
                dst.cast::<super::borrow::VmStrRef>(),
                super::borrow::VmStrRef::new_static(text),
            );
        }
        Ok(())
    }

    unsafe fn read_str_ref_slot(
        &self,
        src: *const u8,
        id: LayoutId,
    ) -> Result<String, RawNativeError> {
        if !matches!(self.vm.layouts().get(id).kind, VmLayoutKind::StrRef) {
            return Err(RawNativeError::from("layout mismatch: expected &str"));
        }
        let str_ref = unsafe { *src.cast::<super::borrow::VmStrRef>() };
        Ok(unsafe { str_ref.as_str() }.to_owned())
    }

    unsafe fn drop_slot_in_place(&self, ptr: *mut u8, id: LayoutId) {
        unsafe { raw_ops::drop_fully_initialized(ptr, id, self.vm.layouts()) };
    }

    unsafe fn take_opaque_value(
        &mut self,
        src: *mut u8,
        id: LayoutId,
    ) -> Result<Box<dyn Any>, RawNativeError> {
        let value =
            unsafe { bridge::slot_to_value_mode(src, id, SlotReadMode::Move, self.vm.linked) }
                .map_err(RawNativeError::from)?;
        Ok(Box::new(value))
    }

    unsafe fn write_opaque_value(
        &mut self,
        value: Box<dyn Any>,
        dst: *mut u8,
        id: LayoutId,
    ) -> Result<(), RawNativeError> {
        let value = value
            .downcast::<Value>()
            .map_err(|_| RawNativeError::from("expected opaque Rils runtime Value"))?;
        unsafe { bridge::value_to_slot(*value, dst, id, self.vm.linked) }
            .map_err(RawNativeError::from)
    }

    unsafe fn init_vec_slot(
        &mut self,
        dst: *mut u8,
        vec_layout: LayoutId,
        len: usize,
        write_elem: RawVecElemWriter<'_>,
    ) -> Result<(), RawNativeError> {
        let Some(elem_layout) = self.vec_elem_layout(vec_layout) else {
            return Err(RawNativeError::from("target slot is not a raw Vec layout"));
        };
        let layouts = Rc::clone(&self.vm.linked.layout_table);
        let mut buf = RawBuf::with_capacity(elem_layout, &layouts, len);
        for i in 0..len {
            let elem_ptr = unsafe { buf.elem_ptr(i) };
            if let Err(msg) = write_elem(i, elem_ptr, self) {
                unsafe { buf.drop_all(&layouts) };
                return Err(RawNativeError::from(msg));
            }
            unsafe { buf.set_len(i + 1) };
        }
        let col = VmCollection(RawCollectionCell::new(RawCollectionData::Vec(buf), layouts));
        unsafe { ptr::write(dst.cast::<VmCollection>(), col) };
        Ok(())
    }

    unsafe fn take_vec_slot(
        &mut self,
        src: *mut u8,
        vec_layout: LayoutId,
        read_elem: RawVecElemReader<'_>,
    ) -> Result<(), RawNativeError> {
        let Some(elem_layout) = self.vec_elem_layout(vec_layout) else {
            return Err(RawNativeError::from("source slot is not a raw Vec layout"));
        };
        let layouts = Rc::clone(&self.vm.linked.layout_table);
        let col = unsafe { ptr::read(src.cast::<VmCollection>()) };
        col.cell()
            .check_structural_mutation()
            .map_err(RawNativeError::from)?;
        let mut buf = {
            let data = unsafe { &mut *col.cell().data.get() };
            match data {
                RawCollectionData::Vec(existing) => {
                    std::mem::replace(existing, RawBuf::new(elem_layout, &layouts))
                }
                _ => {
                    return Err(RawNativeError::from(
                        "source collection slot does not hold Vec storage",
                    ));
                }
            }
        };
        drop(col);
        let len = buf.len();
        for i in 0..len {
            let elem_ptr = unsafe { buf.elem_ptr(i) };
            if let Err(msg) = read_elem(elem_ptr, self) {
                if i + 1 < len {
                    unsafe { buf.drop_range(i + 1, len, &layouts) };
                }
                buf.set_len_zero();
                unsafe { buf.drop_all(&layouts) };
                return Err(RawNativeError::from(msg));
            }
        }
        buf.set_len_zero();
        unsafe { buf.drop_all(&layouts) };
        Ok(())
    }

    unsafe fn read_vec_ref_slot(
        &mut self,
        src: *const u8,
        vec_layout: LayoutId,
        read_elem: rils_native::RawVecElemRefReader<'_>,
    ) -> Result<(), RawNativeError> {
        if self.vec_elem_layout(vec_layout).is_none() {
            return Err(RawNativeError::from("source slot is not a raw Vec layout"));
        }
        let col = unsafe { &*src.cast::<VmCollection>() };
        let cell = Rc::clone(&col.0);
        let len = {
            let data = unsafe { &*cell.data.get() };
            match data {
                RawCollectionData::Vec(buf) => buf.len(),
                _ => {
                    return Err(RawNativeError::from(
                        "source collection slot does not hold Vec storage",
                    ));
                }
            }
        };
        for i in 0..len {
            let elem_ptr = {
                let data = unsafe { &*cell.data.get() };
                match data {
                    RawCollectionData::Vec(buf) => unsafe { buf.elem_ptr(i) as *const u8 },
                    _ => unreachable!(),
                }
            };
            read_elem(elem_ptr, self).map_err(RawNativeError::from)?;
        }
        Ok(())
    }
}

impl VirtualMachine<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::image) fn exec_call_native_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        plan: &RawNativePlan,
        args: &[SlotRef],
        direct_arg0: Option<DirectLocalBorrow>,
        direct_arg1: Option<DirectLocalBorrow>,
        span: Span,
    ) -> Result<(), BytecodeError> {
        match plan {
            RawNativePlan::Numeric(plan) => self.exec_numeric_raw(base, dst, *plan, args, span),
            RawNativePlan::Float(plan) => self.exec_float_raw(base, dst, *plan, args, span),
            RawNativePlan::String(plan) => self.exec_string_raw(base, dst, *plan, args, span),
            RawNativePlan::StrSlice(plan) => self.exec_str_slice_raw(base, dst, *plan, args, span),
            RawNativePlan::Slice(plan) => self.exec_slice_raw(base, dst, plan, args, span),
            RawNativePlan::OptionResult(plan) => {
                self.exec_option_result_raw(base, dst, *plan, args, span)
            }
            RawNativePlan::Cursor(plan) => {
                self.exec_cursor_raw(base, frame_depth, dst, *plan, args, direct_arg0, span)
            }
            RawNativePlan::SeqCollection(plan) => self.exec_seq_collection_raw(
                base,
                frame_depth,
                dst,
                plan,
                args,
                direct_arg0,
                direct_arg1,
                span,
            ),
            RawNativePlan::MapSet(plan) => self.exec_map_set_raw(
                base,
                frame_depth,
                dst,
                plan,
                args,
                direct_arg0,
                direct_arg1,
                span,
            ),
            RawNativePlan::DirectFn {
                func,
                ref_param_mask,
            } => {
                let mut stack_slots: [RawSlot; 8] = [RawSlot {
                    ptr: ptr::null_mut(),
                    layout_id: LayoutId(0),
                    is_ref: false,
                }; 8];
                let mut overflow_slots = Vec::new();
                let raw_slots: &[RawSlot] = if args.len() <= stack_slots.len() {
                    for (i, &arg) in args.iter().enumerate() {
                        stack_slots[i] = RawSlot {
                            ptr: unsafe { base.add(arg.byte_offset as usize) },
                            layout_id: arg.layout_id,
                            is_ref: i < 64 && ((*ref_param_mask >> i) & 1) != 0,
                        };
                    }
                    &stack_slots[..args.len()]
                } else {
                    overflow_slots.extend(args.iter().enumerate().map(|(i, &arg)| RawSlot {
                        ptr: unsafe { base.add(arg.byte_offset as usize) },
                        layout_id: arg.layout_id,
                        is_ref: i < 64 && ((*ref_param_mask >> i) & 1) != 0,
                    }));
                    &overflow_slots
                };
                // Clear moved by-value drop bits before invoking so unwind cannot double-drop.
                let flags = base.cast::<u64>();
                for (i, &arg) in args.iter().enumerate() {
                    let is_ref = i < 64 && ((*ref_param_mask >> i) & 1) != 0;
                    if !is_ref && arg.drop_bit_len > 0 {
                        unsafe {
                            raw_ops::bits_clear_range(flags, arg.drop_bit_start, arg.drop_bit_len);
                        }
                    }
                }
                let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
                let result = {
                    let mut ctx = VmRawContext { vm: self, span };
                    unsafe { func(&mut ctx, raw_slots, dst_ptr) }
                };
                for (i, &arg) in args.iter().enumerate() {
                    let is_ref = i < 64 && ((*ref_param_mask >> i) & 1) != 0;
                    if is_ref && arg.drop_bit_len > 0 {
                        self.exec_drop_register(base, arg);
                    }
                }
                result.map_err(|err| BytecodeError::new(err.message, span))?;
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
        }
    }

    /// Resolves a direct linear `VmRef` (`Stack` / `HeapTemp` / `Container`) to its target pointer
    /// without re-checking `LayoutTable` (callers already validated `VmRef` at link time).
    #[inline(always)]
    pub(in crate::image) fn deref_direct_ref(
        &self,
        base: *mut u8,
        slot: SlotRef,
    ) -> Option<(VmRef, *mut u8)> {
        let vm_ref = unsafe { ptr::read(base.add(slot.byte_offset as usize).cast::<VmRef>()) };
        if unsafe { vm_ref.dynamic_guard() }.is_none() {
            Some((vm_ref, vm_ref.target.as_ptr()))
        } else {
            None
        }
    }

    /// Resolves either a fused ephemeral [`DirectLocalBorrow`] (zero `VmRef`/`BorrowHeader` churn)
    /// or a standard `VmRef` argument slot into `(target_depth, target_ptr)`.
    ///
    /// Returns `Ok(None)` when the `VmRef` is dynamic or fails mutability and must take the
    /// `exec_call_native` fallback.
    #[inline(always)]
    pub(in crate::image) fn resolve_direct_ref(
        &self,
        base: *mut u8,
        frame_depth: u16,
        slot: SlotRef,
        direct: Option<DirectLocalBorrow>,
        require_mut: bool,
        span: Span,
    ) -> Result<Option<(u16, *mut u8)>, BytecodeError> {
        if let Some(d) = direct {
            if require_mut && !d.mutable {
                return Err(BytecodeError::new(
                    "cannot mutably borrow immutable local",
                    span,
                ));
            }
            unsafe {
                if d.local_bit != u16::MAX && !raw_ops::bit_get(base.cast::<u64>(), d.local_bit) {
                    return Err(BytecodeError::new(
                        "use of moved or uninitialized local",
                        span,
                    ));
                }
                return Ok(Some((frame_depth, base.add(usize::from(d.src_off)))));
            }
        }
        let Some((vm_ref, target)) = self.deref_direct_ref(base, slot) else {
            return Ok(None);
        };
        if require_mut && !vm_ref.is_mutable() {
            return Ok(None);
        }
        Ok(Some((unsafe { vm_ref.frame_depth() }, target)))
    }

    /// Fast inline drop for a known `VmRef` register argument (skips `LayoutTable` lookup).
    #[inline(always)]
    pub(in crate::image) fn drop_vm_ref_slot(
        &self,
        base: *mut u8,
        slot: SlotRef,
        direct: Option<DirectLocalBorrow>,
    ) {
        if direct.is_none() && slot.drop_bit_len > 0 {
            let flags = base.cast::<u64>();
            unsafe {
                if raw_ops::bit_get(flags, slot.drop_bit_start) {
                    raw_ops::bit_clear(flags, slot.drop_bit_start);
                    (*base.add(slot.byte_offset as usize).cast::<VmRef>()).drop_ref();
                }
            }
        }
    }

    /// Fast inline drop for a known `VmStrRef` (`&str`) register argument.
    #[inline(always)]
    pub(in crate::image) fn drop_str_ref_slot(&self, base: *mut u8, slot: SlotRef) {
        if slot.drop_bit_len > 0 {
            let flags = base.cast::<u64>();
            unsafe {
                if raw_ops::bit_get(flags, slot.drop_bit_start) {
                    raw_ops::bit_clear(flags, slot.drop_bit_start);
                    (*base.add(slot.byte_offset as usize).cast::<VmStrRef>()).drop_ref();
                }
            }
        }
    }

    /// Fast inline drop for a known `VmString` register argument (1-byte inline SSO fast path).
    #[inline(always)]
    pub(in crate::image) fn drop_vm_string_slot(&self, base: *mut u8, slot: SlotRef) {
        if slot.drop_bit_len > 0 {
            let flags = base.cast::<u64>();
            unsafe {
                if raw_ops::bit_get(flags, slot.drop_bit_start) {
                    raw_ops::bit_clear(flags, slot.drop_bit_start);
                    ptr::drop_in_place(base.add(slot.byte_offset as usize).cast::<VmString>());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BytecodeHost, ExecutionLimits, compile,
        image::vm::{VirtualMachine, VmState},
    };
    use rils_frontend::types::{IntegerType, Type};

    unsafe fn raw_add_twice_reentrant(
        ctx: &mut dyn RawVmContext,
        args: &[RawSlot],
        ret: *mut u8,
    ) -> Result<(), RawNativeError> {
        let view = ctx.layout_view(args[0].layout_id);
        assert_eq!(view.size, 4);
        assert!(view.is_copy);
        let x = unsafe { ptr::read(args[0].ptr.cast::<i32>()) };
        let fn_id = unsafe { ptr::read(args[1].ptr.cast::<u32>()) };
        let mut arg_val = x + 1;
        let call_args = [RawSlot {
            ptr: (&mut arg_val as *mut i32).cast::<u8>(),
            layout_id: args[0].layout_id,
            is_ref: false,
        }];
        let mut inner_ret = 0i32;
        unsafe {
            ctx.call_fn_reentrant(
                fn_id,
                &call_args,
                (&mut inner_ret as *mut i32).cast::<u8>(),
                args[0].layout_id,
            )?;
            ptr::write(ret.cast::<i32>(), inner_ret * 2);
        }
        Ok(())
    }

    #[test]
    fn direct_raw_native_fn_reads_raw_slots_and_reenters_vm_without_value_boxing() {
        let source = r#"
            pub fn double_plus(x: i32) -> i32 { x + 10 }
            pub fn main() -> i32 { double_plus(1) }
        "#;
        let module = compile(source).unwrap();
        let linked = module.link(&BytecodeHost::standard()).unwrap();
        let fn_idx = linked
            .module()
            .functions
            .iter()
            .position(|f| f.name == "double_plus")
            .unwrap();
        let i32_id = linked
            .layout_table()
            .layout_id(&Type::Integer(IntegerType::I32))
            .unwrap();
        let u32_id = linked
            .layout_table()
            .layout_id(&Type::Integer(IntegerType::U32))
            .unwrap();

        let mut state = VmState::new(None, ExecutionLimits::default());
        let mut vm = VirtualMachine::from_linked(&linked.inner, &mut state);
        let mut ctx = VmRawContext {
            vm: &mut vm,
            span: Span::default(),
        };
        let mut x = 5i32;
        let mut fn_id = fn_idx as u32;
        let mut out = 0i32;
        let slots = [
            RawSlot {
                ptr: (&mut x as *mut i32).cast::<u8>(),
                layout_id: i32_id,
                is_ref: false,
            },
            RawSlot {
                ptr: (&mut fn_id as *mut u32).cast::<u8>(),
                layout_id: u32_id,
                is_ref: false,
            },
        ];
        let func: RawNativeFn = raw_add_twice_reentrant;
        unsafe { func(&mut ctx, &slots, (&mut out as *mut i32).cast::<u8>()) }.unwrap();
        // (5 + 1) + 10 = 16; 16 * 2 = 32
        assert_eq!(out, 32);
    }
}
