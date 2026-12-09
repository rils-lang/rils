//! Link-time bound `Ord` and `Clone` dispatchers for VM containers.

use std::{
    cmp::Ordering,
    ptr::{self, NonNull},
    rc::Rc,
};

use rils_execution::value::Value;
use rils_native::LayoutId;

use crate::{
    image::{
        BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
        borrow::{BorrowHeader, VmRef, VmStrRef},
        bridge::{self, SlotReadMode},
        containers::{
            RawCollectionCell, RawCollectionData, VmCollection, VmCollectionKind, raw_buf::RawBuf,
        },
        raw_native::collections::IterBorrowGuard,
        raw_ops,
    },
    types::IntegerType,
};

use super::find_trait_impl_method;

// ---------------------------------------------------------------------------
// OrdDispatch
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(in crate::image) enum OrdDispatch {
    Unit,
    Bool,
    Char,
    Int(IntegerType),
    String,
    StrRef,
    Tuple(Box<[(u32, OrdDispatch)]>),
    Array {
        length: usize,
        stride: u32,
        item: Box<OrdDispatch>,
    },
    Option {
        item_offset: u32,
        item: Box<OrdDispatch>,
    },
    Result {
        payload_offset: u32,
        ok: Box<OrdDispatch>,
        err: Box<OrdDispatch>,
    },
    Script {
        fn_idx: usize,
        ref_layout: LayoutId,
    },
    DynamicFallback(LayoutId),
}

impl OrdDispatch {
    pub(in crate::image) fn resolve(
        layout_id: LayoutId,
        layouts: &LayoutTable,
        module: &BytecodeModule,
    ) -> Self {
        let layout = layouts.get(layout_id);
        if matches!(
            layout.kind,
            VmLayoutKind::Record { .. } | VmLayoutKind::Variant { .. }
        ) {
            if let Some(fn_idx) =
                find_trait_impl_method(module, &layout.ty, "core::cmp::Ord", "cmp", |f| {
                    f.parameter_count == 2 && f.parameter_types[0] == f.parameter_types[1]
                })
                && let Some(ref_layout) =
                    layouts.layout_id(&module.functions[fn_idx].parameter_types[0])
            {
                return Self::Script { fn_idx, ref_layout };
            }
            return Self::DynamicFallback(layout_id);
        }
        match &layout.kind {
            VmLayoutKind::Unit => Self::Unit,
            VmLayoutKind::Bool => Self::Bool,
            VmLayoutKind::Char => Self::Char,
            VmLayoutKind::Integer(kind) => Self::Int(*kind),
            VmLayoutKind::String => Self::String,
            VmLayoutKind::StrRef => Self::StrRef,
            VmLayoutKind::Tuple { fields, .. } => {
                let mut parts = Vec::with_capacity(fields.len());
                for f in fields {
                    let sub = Self::resolve(f.layout_id, layouts, module);
                    if !sub.is_builtin() {
                        return Self::DynamicFallback(layout_id);
                    }
                    parts.push((f.offset, sub));
                }
                Self::Tuple(parts.into_boxed_slice())
            }
            VmLayoutKind::Array {
                item,
                length,
                stride,
                ..
            } => {
                let sub = Self::resolve(*item, layouts, module);
                if sub.is_builtin() {
                    Self::Array {
                        length: *length,
                        stride: *stride,
                        item: Box::new(sub),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            VmLayoutKind::Option { item, item_offset } => {
                let sub = Self::resolve(*item, layouts, module);
                if sub.is_builtin() {
                    Self::Option {
                        item_offset: *item_offset,
                        item: Box::new(sub),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } => {
                let ok_d = Self::resolve(*ok, layouts, module);
                let err_d = Self::resolve(*err, layouts, module);
                if ok_d.is_builtin() && err_d.is_builtin() {
                    Self::Result {
                        payload_offset: *payload_offset,
                        ok: Box::new(ok_d),
                        err: Box::new(err_d),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            _ => Self::DynamicFallback(layout_id),
        }
    }

    #[inline]
    pub(in crate::image) fn is_builtin(&self) -> bool {
        !matches!(self, Self::Script { .. } | Self::DynamicFallback(_))
    }

    #[inline]
    pub(in crate::image) unsafe fn cmp_builtin(&self, a: *const u8, b: *const u8) -> Ordering {
        match self {
            Self::Unit => Ordering::Equal,
            Self::Bool => unsafe { (*a.cast::<bool>()).cmp(&*b.cast::<bool>()) },
            Self::Char => unsafe { ptr::read(a.cast::<char>()).cmp(&ptr::read(b.cast::<char>())) },
            Self::Int(kind) => match kind {
                IntegerType::I8 => unsafe { (*a.cast::<i8>()).cmp(&*b.cast::<i8>()) },
                IntegerType::I16 => unsafe {
                    ptr::read(a.cast::<i16>()).cmp(&ptr::read(b.cast::<i16>()))
                },
                IntegerType::I32 => unsafe {
                    ptr::read(a.cast::<i32>()).cmp(&ptr::read(b.cast::<i32>()))
                },
                IntegerType::I64 => unsafe {
                    ptr::read(a.cast::<i64>()).cmp(&ptr::read(b.cast::<i64>()))
                },
                IntegerType::I128 => unsafe {
                    ptr::read(a.cast::<i128>()).cmp(&ptr::read(b.cast::<i128>()))
                },
                IntegerType::Isize => unsafe {
                    ptr::read(a.cast::<isize>()).cmp(&ptr::read(b.cast::<isize>()))
                },
                IntegerType::U8 => unsafe { (*a).cmp(&*b) },
                IntegerType::U16 => unsafe {
                    ptr::read(a.cast::<u16>()).cmp(&ptr::read(b.cast::<u16>()))
                },
                IntegerType::U32 => unsafe {
                    ptr::read(a.cast::<u32>()).cmp(&ptr::read(b.cast::<u32>()))
                },
                IntegerType::U64 => unsafe {
                    ptr::read(a.cast::<u64>()).cmp(&ptr::read(b.cast::<u64>()))
                },
                IntegerType::U128 => unsafe {
                    ptr::read(a.cast::<u128>()).cmp(&ptr::read(b.cast::<u128>()))
                },
                IntegerType::Usize => unsafe {
                    ptr::read(a.cast::<usize>()).cmp(&ptr::read(b.cast::<usize>()))
                },
            },
            Self::String => unsafe { (*a.cast::<VmString>()).cmp(&*b.cast::<VmString>()) },
            Self::StrRef => unsafe {
                (*a.cast::<VmStrRef>())
                    .as_str()
                    .cmp((*b.cast::<VmStrRef>()).as_str())
            },
            Self::Tuple(fields) => {
                for (off, sub) in fields {
                    let ord =
                        unsafe { sub.cmp_builtin(a.add(*off as usize), b.add(*off as usize)) };
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                Ordering::Equal
            }
            Self::Array {
                length,
                stride,
                item,
            } => {
                for i in 0..*length {
                    let off = i * (*stride as usize);
                    let ord = unsafe { item.cmp_builtin(a.add(off), b.add(off)) };
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                Ordering::Equal
            }
            Self::Option { item_offset, item } => {
                let ta = unsafe { *a };
                let tb = unsafe { *b };
                match ta.cmp(&tb) {
                    Ordering::Equal if ta == 1 => unsafe {
                        item.cmp_builtin(a.add(*item_offset as usize), b.add(*item_offset as usize))
                    },
                    other => other,
                }
            }
            Self::Result {
                payload_offset,
                ok,
                err,
            } => {
                let ta = unsafe { ptr::read(a.cast::<u32>()) };
                let tb = unsafe { ptr::read(b.cast::<u32>()) };
                match ta.cmp(&tb) {
                    Ordering::Equal => {
                        let off = *payload_offset as usize;
                        if ta == 0 {
                            unsafe { ok.cmp_builtin(a.add(off), b.add(off)) }
                        } else {
                            unsafe { err.cmp_builtin(a.add(off), b.add(off)) }
                        }
                    }
                    other => other,
                }
            }
            Self::Script { .. } | Self::DynamicFallback(_) => unreachable!(),
        }
    }

    pub(in crate::image) unsafe fn cmp_vm(
        &self,
        vm: &mut VirtualMachine<'_>,
        a: *const u8,
        b: *const u8,
        span: Span,
    ) -> Result<Ordering, BytecodeError> {
        match self {
            Self::Script { fn_idx, ref_layout } => {
                let cur_depth = vm.frame().depth;
                let hdr_a = BorrowHeader::with_coarse(cur_depth, 0, true);
                let hdr_b = BorrowHeader::with_coarse(cur_depth, 0, true);
                let ref_a = unsafe {
                    VmRef::new_stack(
                        NonNull::new_unchecked(a.cast_mut()),
                        &hdr_a as *const BorrowHeader,
                        false,
                    )
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let ref_b = unsafe {
                    VmRef::new_stack(
                        NonNull::new_unchecked(b.cast_mut()),
                        &hdr_b as *const BorrowHeader,
                        false,
                    )
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                // `core::cmp::Ordering` is a unit-only enum represented as a single `u32` tag
                // (0 = Less, 1 = Equal, 2 = Greater), or a `Value` if RustLeaf.
                let ret_layout = vm.linked.frame_plans[*fn_idx].return_layout;
                let mut ret_buf = [0u128; 4];
                let ret_ptr = ret_buf.as_mut_ptr().cast::<u8>();
                unsafe {
                    vm.call_fn_raw(
                        *fn_idx,
                        &[
                            ((&ref_a as *const VmRef).cast::<u8>(), *ref_layout),
                            ((&ref_b as *const VmRef).cast::<u8>(), *ref_layout),
                        ],
                        &[],
                        ret_ptr,
                        span,
                    )?;
                }
                let ord = match vm.layouts().get(ret_layout).kind {
                    VmLayoutKind::Variant { .. } => {
                        let tag = unsafe { ptr::read(ret_ptr.cast::<u32>()) };
                        match tag {
                            0 => Ordering::Less,
                            1 => Ordering::Equal,
                            2 => Ordering::Greater,
                            _ => {
                                return Err(BytecodeError::new(
                                    "Ord::cmp returned invalid Ordering discriminant",
                                    span,
                                ));
                            }
                        }
                    }
                    _ => {
                        let val = unsafe {
                            bridge::slot_to_value_mode(
                                ret_ptr,
                                ret_layout,
                                SlotReadMode::Move,
                                vm.linked,
                            )
                        }
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                        let tag = crate::runtime_builtins::read_native(&val, |read| match read {
                            rils_native::NativeRead::View(view) => view.variant_index(),
                            _ => Err("Ord::cmp must return Ordering".into()),
                        })
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                        match tag {
                            0 => Ordering::Less,
                            1 => Ordering::Equal,
                            2 => Ordering::Greater,
                            _ => {
                                return Err(BytecodeError::new(
                                    "Ord::cmp returned invalid Ordering discriminant",
                                    span,
                                ));
                            }
                        }
                    }
                };
                Ok(ord)
            }
            Self::DynamicFallback(layout_id) => {
                let va = unsafe {
                    bridge::slot_to_value_mode(a, *layout_id, SlotReadMode::Snapshot, vm.linked)
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let vb = unsafe {
                    bridge::slot_to_value_mode(b, *layout_id, SlotReadMode::Snapshot, vm.linked)
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                crate::runtime_builtins::compare_script(
                    &va,
                    &vb,
                    &mut |receiver, trait_name, method, arguments| {
                        vm.invoke_context_trait(receiver, trait_name, method, arguments, span)
                    },
                )
                .map_err(|err| match err {
                    crate::runtime_builtins::NativeCallError::Bridge(msg) => {
                        BytecodeError::new(msg, span)
                    }
                    crate::runtime_builtins::NativeCallError::Callback(e) => e,
                })
            }
            _ => Ok(unsafe { self.cmp_builtin(a, b) }),
        }
    }
}

// ---------------------------------------------------------------------------
// CloneDispatch
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(in crate::image) enum CloneDispatch {
    BitwiseCopy(u32),
    String,
    CopyViaRawOps(LayoutId),
    Tuple(Box<[(u32, LayoutId, CloneDispatch)]>),
    Array {
        elem_layout: LayoutId,
        elem_stride: u32,
        len: usize,
        elem: Box<CloneDispatch>,
    },
    Option {
        item_offset: u32,
        item: Box<CloneDispatch>,
    },
    Result {
        payload_offset: u32,
        ok: Box<CloneDispatch>,
        err: Box<CloneDispatch>,
    },
    Vec {
        elem_layout: LayoutId,
        elem: Box<CloneDispatch>,
    },
    Script {
        fn_idx: usize,
        ref_layout: LayoutId,
    },
    DynamicFallback(LayoutId),
}

impl CloneDispatch {
    pub(in crate::image) fn resolve(
        layout_id: LayoutId,
        layouts: &LayoutTable,
        module: &BytecodeModule,
    ) -> Self {
        let layout = layouts.get(layout_id);
        if layout.is_bitwise_copy() {
            return Self::BitwiseCopy(layout.size);
        }
        if matches!(layout.kind, VmLayoutKind::String) {
            return Self::String;
        }
        if layout.is_copy()
            && (!layout.contains_refs()
                || matches!(
                    layout.kind,
                    VmLayoutKind::VmRef { mutable: false, .. }
                        | VmLayoutKind::StrRef
                        | VmLayoutKind::SliceRef { mutable: false, .. }
                ))
        {
            return Self::CopyViaRawOps(layout_id);
        }
        if matches!(
            layout.kind,
            VmLayoutKind::Record { .. } | VmLayoutKind::Variant { .. }
        ) {
            if let Some(fn_idx) =
                find_trait_impl_method(module, &layout.ty, "core::clone::Clone", "clone", |f| {
                    f.parameter_count == 1
                })
                && let Some(ref_layout) =
                    layouts.layout_id(&module.functions[fn_idx].parameter_types[0])
            {
                return Self::Script { fn_idx, ref_layout };
            }
            return Self::DynamicFallback(layout_id);
        }
        match &layout.kind {
            VmLayoutKind::Tuple { fields, .. } => {
                let mut parts = Vec::with_capacity(fields.len());
                for f in fields {
                    let sub = Self::resolve(f.layout_id, layouts, module);
                    parts.push((f.offset, f.layout_id, sub));
                }
                Self::Tuple(parts.into_boxed_slice())
            }
            VmLayoutKind::Array {
                item,
                length,
                stride,
                ..
            } => {
                let sub = Self::resolve(*item, layouts, module);
                Self::Array {
                    elem_layout: *item,
                    elem_stride: *stride,
                    len: *length,
                    elem: Box::new(sub),
                }
            }
            VmLayoutKind::Option { item, item_offset } => {
                let sub = Self::resolve(*item, layouts, module);
                Self::Option {
                    item_offset: *item_offset,
                    item: Box::new(sub),
                }
            }
            VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } => {
                let ok_d = Self::resolve(*ok, layouts, module);
                let err_d = Self::resolve(*err, layouts, module);
                Self::Result {
                    payload_offset: *payload_offset,
                    ok: Box::new(ok_d),
                    err: Box::new(err_d),
                }
            }
            VmLayoutKind::VmCollection {
                kind: VmCollectionKind::Vec,
                entry_layout: Some(elem),
                ..
            } => Self::Vec {
                elem_layout: *elem,
                elem: Box::new(Self::resolve(*elem, layouts, module)),
            },
            _ => Self::DynamicFallback(layout_id),
        }
    }

    #[inline]
    pub(in crate::image) fn is_builtin(&self) -> bool {
        match self {
            Self::BitwiseCopy(_) | Self::String | Self::CopyViaRawOps(_) => true,
            Self::Tuple(fields) => fields.iter().all(|(_, _, sub)| sub.is_builtin()),
            Self::Array { elem, .. } | Self::Vec { elem, .. } => elem.is_builtin(),
            Self::Option { item, .. } => item.is_builtin(),
            Self::Result { ok, err, .. } => ok.is_builtin() && err.is_builtin(),
            Self::Script { .. } | Self::DynamicFallback(_) => false,
        }
    }

    pub(in crate::image) unsafe fn clone_raw(
        &self,
        vm: &mut VirtualMachine<'_>,
        src: *const u8,
        dst: *mut u8,
        span: Span,
    ) -> Result<(), BytecodeError> {
        match self {
            Self::BitwiseCopy(size) => {
                if *size > 0 {
                    unsafe { ptr::copy_nonoverlapping(src, dst, *size as usize) };
                }
                Ok(())
            }
            Self::String => {
                let cloned = unsafe { &*src.cast::<VmString>() }.clone();
                unsafe { ptr::write(dst.cast::<VmString>(), cloned) };
                Ok(())
            }
            Self::CopyViaRawOps(layout_id) => {
                unsafe { raw_ops::copy_in_place(src, dst, *layout_id, vm.layouts()) }
                    .map_err(|msg| BytecodeError::new(msg, span))
            }
            Self::Tuple(fields) => {
                for (index, (off, _, sub)) in fields.iter().enumerate() {
                    if let Err(err) = unsafe {
                        sub.clone_raw(vm, src.add(*off as usize), dst.add(*off as usize), span)
                    } {
                        for (prev_off, prev_layout, _) in fields[..index].iter().rev() {
                            unsafe {
                                raw_ops::drop_fully_initialized(
                                    dst.add(*prev_off as usize),
                                    *prev_layout,
                                    vm.layouts(),
                                );
                            }
                        }
                        return Err(err);
                    }
                }
                Ok(())
            }
            Self::Array {
                elem_layout,
                elem_stride,
                len,
                elem,
            } => {
                let stride = *elem_stride as usize;
                for index in 0..*len {
                    let off = index * stride;
                    if let Err(err) =
                        unsafe { elem.clone_raw(vm, src.add(off), dst.add(off), span) }
                    {
                        for prev in (0..index).rev() {
                            unsafe {
                                raw_ops::drop_fully_initialized(
                                    dst.add(prev * stride),
                                    *elem_layout,
                                    vm.layouts(),
                                );
                            }
                        }
                        return Err(err);
                    }
                }
                Ok(())
            }
            Self::Option { item_offset, item } => {
                let tag = unsafe { *src };
                unsafe { *dst = tag };
                if tag == 1 {
                    unsafe {
                        item.clone_raw(
                            vm,
                            src.add(*item_offset as usize),
                            dst.add(*item_offset as usize),
                            span,
                        )?;
                    }
                }
                Ok(())
            }
            Self::Result {
                payload_offset,
                ok,
                err,
            } => {
                let tag = unsafe { ptr::read(src.cast::<u32>()) };
                unsafe { ptr::write(dst.cast::<u32>(), tag) };
                let off = *payload_offset as usize;
                if tag == 0 {
                    unsafe { ok.clone_raw(vm, src.add(off), dst.add(off), span) }
                } else {
                    unsafe { err.clone_raw(vm, src.add(off), dst.add(off), span) }
                }
            }
            Self::Vec { elem_layout, elem } => {
                let src_cell = Rc::clone(unsafe { &*src.cast::<VmCollection>() }.cell());
                let len = unsafe { &*src_cell.data.get() }.len();
                let _guard = IterBorrowGuard::acquire(&src_cell, span)?;
                let mut dst_buf = RawBuf::try_with_capacity(*elem_layout, vm.layouts(), len)
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                for index in 0..len {
                    let src_elem = {
                        let RawCollectionData::Vec(buf) = (unsafe { &*src_cell.data.get() }) else {
                            unreachable!("expected Vec backing in CloneDispatch::Vec");
                        };
                        unsafe { buf.elem_ptr(index) }
                    };
                    let dst_elem = unsafe { dst_buf.elem_ptr(index) };
                    if let Err(err) = unsafe { elem.clone_raw(vm, src_elem, dst_elem, span) } {
                        unsafe { dst_buf.drop_all(vm.layouts()) };
                        return Err(err);
                    }
                    unsafe { dst_buf.set_len(index + 1) };
                }
                let col = VmCollection(RawCollectionCell::new(
                    RawCollectionData::Vec(dst_buf),
                    Rc::clone(&vm.linked.layout_table),
                ));
                unsafe { ptr::write(dst.cast::<VmCollection>(), col) };
                Ok(())
            }
            Self::Script { fn_idx, ref_layout } => {
                let cur_depth = vm.frame().depth;
                let hdr = BorrowHeader::with_coarse(cur_depth, 0, true);
                let src_ref = unsafe {
                    VmRef::new_stack(
                        NonNull::new_unchecked(src.cast_mut()),
                        &hdr as *const BorrowHeader,
                        false,
                    )
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                unsafe {
                    vm.call_fn_raw(
                        *fn_idx,
                        &[((&src_ref as *const VmRef).cast::<u8>(), *ref_layout)],
                        &[],
                        dst,
                        span,
                    )
                }
            }
            Self::DynamicFallback(layout_id) => {
                let val = unsafe {
                    bridge::slot_to_value_mode(src, *layout_id, SlotReadMode::Snapshot, vm.linked)
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let slot = std::rc::Rc::new(std::cell::RefCell::new(
                    rils_execution::environment::StorageSlot::uninitialized(false),
                ));
                slot.borrow_mut().initialize(val);
                let val_ref = Value::from_reference(std::rc::Rc::new(
                    rils_execution::value::ReferenceValue::new_storage(slot, false),
                ));
                let clone_symbol = rils_builtins::builtin_member("core::clone::Clone", "clone")
                    .and_then(|m| m.native_symbol)
                    .ok_or_else(|| {
                        BytecodeError::new("native entry `Clone::clone` is unavailable", span)
                    })?;
                let declarations = std::rc::Rc::clone(&vm.linked.native_context);
                let cloned = crate::runtime_builtins::call_native_context_symbol_with_declarations(
                    clone_symbol,
                    &[val_ref],
                    &declarations,
                    &mut |receiver, trait_name, method, arguments| {
                        vm.invoke_context_trait(receiver, trait_name, method, arguments, span)
                    },
                )
                .ok_or_else(|| {
                    BytecodeError::new(
                        format!("native entry `{clone_symbol}` is unavailable"),
                        span,
                    )
                })?
                .map_err(|err| match err {
                    crate::runtime_builtins::NativeCallError::Bridge(msg) => {
                        BytecodeError::new(msg, span)
                    }
                    crate::runtime_builtins::NativeCallError::Callback(e) => e,
                })?;
                unsafe { bridge::value_to_slot(cloned, dst, *layout_id, vm.linked) }
                    .map_err(|msg| BytecodeError::new(msg, span))
            }
        }
    }
}
