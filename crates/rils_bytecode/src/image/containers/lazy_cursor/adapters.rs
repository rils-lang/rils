//! Zero-boxing VM implementations for `zip`, `chain`, `flat_map`, `flatten`,
//! `take_while`, `skip_while`, `copied`, `cloned`, and `IntoIterator` conversion.

use std::{
    ptr::{self, NonNull},
    rc::Rc,
};

use rils_execution::value::{LazyKind, LazySource, Value};
use rils_native::LayoutId;

use crate::{
    image::{
        BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind,
        borrow::{BorrowHeader, HeapTempGuard, VmCallable, VmRef, VmRefKind},
        bridge::{self, SlotReadMode},
        containers::{
            RawCollectionCell, RawCollectionData, VmCollection, VmCollectionKind, VmCursor,
            VmCursorState, raw_buf::RawBuf,
        },
        raw_native::cursor::LazySourcePlan,
        raw_ops,
    },
    types::Type,
};

use super::{
    ScratchSlot, VmLazyAdapter, VmLazyKind, VmLazySource, VmNativeCallbacks, lazy_source_to_value,
};

/// Link-time conversion strategy from an arbitrary `IntoIterator` value to a [`VmLazySource`].
#[derive(Clone, Copy)]
pub(in crate::image) enum VmIntoIterPlan {
    AlreadyIterator(LazySourcePlan),
    Collection(VmCollectionKind),
    Array {
        elem_layout: LayoutId,
        length: usize,
        stride: u32,
    },
    ScriptIntoIter {
        into_iter_fn: usize,
        iter_layout: LayoutId,
        iter_source: LazySourcePlan,
    },
    Dynamic,
}

impl VmIntoIterPlan {
    pub(in crate::image) fn is_non_reentrant(self) -> bool {
        !matches!(self, Self::ScriptIntoIter { .. } | Self::Dynamic)
    }
}

pub(in crate::image) fn resolve_lazy_source_layout(
    layout_id: LayoutId,
    layouts: &LayoutTable,
    module: &BytecodeModule,
) -> (LazySourcePlan, Option<LayoutId>) {
    let layout = layouts.get(layout_id);
    if let VmLayoutKind::VmCursor { item_layout, .. } = layout.kind {
        return (LazySourcePlan::Cursor, item_layout);
    }
    if let Type::Named { name, arguments } = &layout.ty {
        if let Some(methods) = module
            .iterators
            .get(&layout.ty.to_string())
            .or_else(|| module.iterators.get(name))
            && let Some(next_function) = methods.next
            && let Some(next_fn) = module.functions.get(next_function)
            && next_fn.capture_count == 0
            && next_fn.parameter_count == 1
            && let Some(ref_layout) = layouts.layout_id(&next_fn.parameter_types[0])
            && let Some(option_layout) = layouts.layout_id(&next_fn.return_type)
            && let VmLayoutKind::Option { item, item_offset } = layouts.get(option_layout).kind
        {
            return (
                LazySourcePlan::Script {
                    next_function,
                    ref_layout,
                    option_layout,
                    item_offset,
                },
                Some(item),
            );
        }
        if matches!(name.as_str(), "Range" | "core::ops::Range")
            && arguments.len() == 1
            && let Some(item_layout) = layouts.layout_id(&arguments[0])
        {
            return (LazySourcePlan::Dynamic, Some(item_layout));
        }
    }
    (LazySourcePlan::Dynamic, None)
}

pub(in crate::image) fn resolve_into_iter_plan(
    layout_id: LayoutId,
    layouts: &LayoutTable,
    module: &BytecodeModule,
) -> (VmIntoIterPlan, Option<LayoutId>) {
    let layout = layouts.get(layout_id);
    if let VmLayoutKind::VmCursor { item_layout, .. } = layout.kind {
        return (
            VmIntoIterPlan::AlreadyIterator(LazySourcePlan::Cursor),
            item_layout,
        );
    }
    if let VmLayoutKind::VmCollection {
        kind, entry_layout, ..
    } = layout.kind
    {
        return (VmIntoIterPlan::Collection(kind), entry_layout);
    }
    if let VmLayoutKind::Array {
        item,
        length,
        stride,
        ..
    } = layout.kind
    {
        return (
            VmIntoIterPlan::Array {
                elem_layout: item,
                length,
                stride,
            },
            Some(item),
        );
    }
    let ty_text = layout.ty.to_string();
    let short_name = match &layout.ty {
        Type::Named { name, .. } => Some(name.as_str()),
        _ => None,
    };
    if let Some(methods) = module
        .iterators
        .get(&ty_text)
        .or_else(|| short_name.and_then(|name| module.iterators.get(name)))
    {
        if let Some(into_iter_fn) = methods.into_iter
            && let Some(func) = module.functions.get(into_iter_fn)
            && func.capture_count == 0
            && func.parameter_count == 1
            && let Some(iter_layout) = layouts.layout_id(&func.return_type)
        {
            let (iter_source, item_layout) =
                resolve_lazy_source_layout(iter_layout, layouts, module);
            return (
                VmIntoIterPlan::ScriptIntoIter {
                    into_iter_fn,
                    iter_layout,
                    iter_source,
                },
                item_layout,
            );
        }
        if methods.next.is_some() {
            let (plan, item_layout) = resolve_lazy_source_layout(layout_id, layouts, module);
            return (VmIntoIterPlan::AlreadyIterator(plan), item_layout);
        }
    }
    if let Type::Named { name, arguments } = &layout.ty
        && matches!(name.as_str(), "Range" | "core::ops::Range")
        && arguments.len() == 1
        && let Some(item_layout) = layouts.layout_id(&arguments[0])
    {
        return (
            VmIntoIterPlan::AlreadyIterator(LazySourcePlan::Dynamic),
            Some(item_layout),
        );
    }
    (VmIntoIterPlan::Dynamic, None)
}

impl VirtualMachine<'_> {
    /// Converts a moved raw slot holding an `IntoIterator` value into a [`VmLazySource`].
    ///
    /// # Safety
    /// `src_ptr` must point to an initialized value of `src_layout` whose ownership transfers
    /// into this function (the caller must have cleared any drop bits).
    pub(in crate::image) unsafe fn convert_raw_into_lazy_source(
        &mut self,
        src_ptr: *mut u8,
        src_layout: LayoutId,
        frame_depth: u16,
        plan: VmIntoIterPlan,
        span: Span,
    ) -> Result<VmLazySource, BytecodeError> {
        match plan {
            VmIntoIterPlan::AlreadyIterator(source_plan) => unsafe {
                self.wrap_moved_lazy_source(src_ptr, src_layout, frame_depth, source_plan, span)
            },
            VmIntoIterPlan::Collection(kind) => {
                let col = unsafe { ptr::read(src_ptr.cast::<VmCollection>()) };
                col.cell()
                    .check_structural_mutation()
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let state = match kind {
                    VmCollectionKind::Vec
                    | VmCollectionKind::BinaryHeap
                    | VmCollectionKind::HashMap
                    | VmCollectionKind::HashSet => VmCursorState::SeqOwned {
                        cell: col.0,
                        index: 0,
                    },
                    VmCollectionKind::VecDeque => VmCursorState::DequeOwned { cell: col.0 },
                    VmCollectionKind::BTreeMap | VmCollectionKind::BTreeSet => {
                        VmCursorState::OrderedOwned {
                            cell: col.0,
                            chunk_idx: 0,
                            elem_idx: 0,
                        }
                    }
                };
                Ok(VmLazySource::Cursor(VmCursor::new(state)))
            }
            VmIntoIterPlan::Array {
                elem_layout,
                length,
                stride,
            } => {
                let mut buf = RawBuf::with_capacity(elem_layout, &self.linked.layout_table, length);
                for index in 0..length {
                    let elem_src = unsafe { src_ptr.add(index * stride as usize) };
                    unsafe { buf.push_raw(elem_src) };
                }
                let cell = RawCollectionCell::new(
                    RawCollectionData::Vec(buf),
                    Rc::clone(&self.linked.layout_table),
                );
                Ok(VmLazySource::Cursor(VmCursor::new(
                    VmCursorState::SeqOwned { cell, index: 0 },
                )))
            }
            VmIntoIterPlan::ScriptIntoIter {
                into_iter_fn,
                iter_layout,
                iter_source,
            } => {
                let iter_vm_layout = self.layouts().get(iter_layout);
                let mut iter_scratch = ScratchSlot::new(
                    iter_vm_layout.size as usize,
                    usize::from(iter_vm_layout.align),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                // Ownership of `src_ptr` moves into `call_fn_raw`.
                unsafe {
                    self.call_fn_raw(
                        into_iter_fn,
                        &[(src_ptr as *const u8, src_layout)],
                        &[],
                        iter_scratch.as_mut_ptr(),
                        span,
                    )?;
                }
                match unsafe {
                    self.wrap_moved_lazy_source(
                        iter_scratch.as_mut_ptr(),
                        iter_layout,
                        frame_depth,
                        iter_source,
                        span,
                    )
                } {
                    Ok(source) => Ok(source),
                    Err(err) => {
                        unsafe {
                            raw_ops::drop_fully_initialized(
                                iter_scratch.as_mut_ptr(),
                                iter_layout,
                                self.layouts(),
                            );
                        }
                        Err(err)
                    }
                }
            }
            VmIntoIterPlan::Dynamic => {
                let val = unsafe {
                    bridge::slot_to_value_mode(src_ptr, src_layout, SlotReadMode::Move, self.linked)
                        .map_err(|msg| BytecodeError::new(msg, span))?
                };
                let converted = {
                    let mut callbacks = VmNativeCallbacks { vm: self, span };
                    let target = Type::of_value(&val);
                    if target.is_some()
                        && let Some(iter) =
                            rils_execution::runtime_builtins::NativeCallbacks::invoke_owned_trait(
                                &mut callbacks,
                                val.clone(),
                                &Type::named("core::iter::IntoIterator"),
                                "into_iter",
                                Vec::new(),
                            )?
                    {
                        iter
                    } else {
                        val
                    }
                };
                Ok(VmLazySource::Dynamic(converted))
            }
        }
    }

    pub(in crate::image) unsafe fn wrap_moved_lazy_source(
        &self,
        src_ptr: *mut u8,
        src_layout: LayoutId,
        frame_depth: u16,
        plan: LazySourcePlan,
        span: Span,
    ) -> Result<VmLazySource, BytecodeError> {
        match plan {
            LazySourcePlan::Cursor => {
                let cursor = unsafe { ptr::read(src_ptr.cast::<VmCursor>()) };
                Ok(VmLazySource::Cursor(cursor))
            }
            LazySourcePlan::Script {
                next_function,
                ref_layout,
                option_layout,
                item_offset,
            } => {
                let storage = unsafe {
                    HeapTempGuard::from_moved(
                        src_ptr,
                        src_layout,
                        Rc::clone(&self.linked.layout_table),
                        frame_depth,
                        span,
                    )?
                };
                Ok(VmLazySource::Script {
                    storage,
                    next_function,
                    ref_layout,
                    option_layout,
                    item_offset,
                })
            }
            LazySourcePlan::Dynamic => {
                let val = unsafe {
                    bridge::slot_to_value_mode(src_ptr, src_layout, SlotReadMode::Move, self.linked)
                        .map_err(|msg| BytecodeError::new(msg, span))?
                };
                Ok(VmLazySource::Dynamic(val))
            }
        }
    }

    /// Executes the 8 extended lazy adapters (`Zip`, `Chain`, `FlatMap`, `Flatten`,
    /// `TakeWhile`, `SkipWhile`, `Copied`, `Cloned`).
    pub(super) unsafe fn advance_extra_lazy_adapter(
        &mut self,
        adapter: &mut VmLazyAdapter,
        dst_ptr: *mut u8,
        dst_layout: LayoutId,
        span: Span,
    ) -> Result<bool, BytecodeError> {
        match &mut adapter.kind {
            VmLazyKind::Zip {
                second,
                left_offset,
                right_offset,
                left_layout,
                right_layout,
            } => {
                let left_off = *left_offset as usize;
                let right_off = *right_offset as usize;
                let l_layout = *left_layout;
                let r_layout = *right_layout;
                let has_left = unsafe {
                    self.advance_lazy_source(
                        &mut adapter.source,
                        dst_ptr.add(left_off),
                        l_layout,
                        span,
                    )?
                };
                if !has_left {
                    return Ok(false);
                }
                match unsafe {
                    self.advance_lazy_source(second, dst_ptr.add(right_off), r_layout, span)
                } {
                    Ok(true) => Ok(true),
                    Ok(false) => {
                        unsafe {
                            raw_ops::drop_fully_initialized(
                                dst_ptr.add(left_off),
                                l_layout,
                                self.layouts(),
                            );
                        }
                        Ok(false)
                    }
                    Err(err) => {
                        unsafe {
                            raw_ops::drop_fully_initialized(
                                dst_ptr.add(left_off),
                                l_layout,
                                self.layouts(),
                            );
                        }
                        Err(err)
                    }
                }
            }
            VmLazyKind::Chain { first_done, second } => {
                if !*first_done {
                    let has = unsafe {
                        self.advance_lazy_source(&mut adapter.source, dst_ptr, dst_layout, span)?
                    };
                    if has {
                        return Ok(true);
                    }
                    *first_done = true;
                }
                unsafe { self.advance_lazy_source(second, dst_ptr, dst_layout, span) }
            }
            VmLazyKind::FlatMap {
                func,
                inner_item_layout,
                iterable_layout,
                into_iter,
                current_inner,
            } => {
                let in_layout = *inner_item_layout;
                let iter_layout = *iterable_layout;
                let plan = *into_iter;
                let in_vm_layout = self.layouts().get(in_layout);
                let mut in_scratch =
                    ScratchSlot::new(in_vm_layout.size as usize, usize::from(in_vm_layout.align))
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                let iter_vm_layout = self.layouts().get(iter_layout);
                let mut iter_scratch = ScratchSlot::new(
                    iter_vm_layout.size as usize,
                    usize::from(iter_vm_layout.align),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let frame_depth = self.state.frames.len() as u16;
                loop {
                    if let Some(inner) = current_inner.as_mut() {
                        let has =
                            unsafe { self.advance_lazy_source(inner, dst_ptr, dst_layout, span)? };
                        if has {
                            return Ok(true);
                        }
                        *current_inner = None;
                    }
                    self.tick_step(span)?;
                    let has_outer = unsafe {
                        self.advance_lazy_source(
                            &mut adapter.source,
                            in_scratch.as_mut_ptr(),
                            in_layout,
                            span,
                        )?
                    };
                    if !has_outer {
                        return Ok(false);
                    }
                    let callable_ptr: *const u8 = (func as *const VmCallable).cast::<u8>();
                    unsafe {
                        self.call_callable_raw(
                            callable_ptr,
                            &[(in_scratch.as_mut_ptr() as *const u8, in_layout)],
                            iter_scratch.as_mut_ptr(),
                            span,
                        )?;
                    }
                    let inner_source = unsafe {
                        self.convert_raw_into_lazy_source(
                            iter_scratch.as_mut_ptr(),
                            iter_layout,
                            frame_depth,
                            plan,
                            span,
                        )?
                    };
                    *current_inner = Some(Box::new(inner_source));
                }
            }
            VmLazyKind::Flatten {
                iterable_layout,
                into_iter,
                current_inner,
            } => {
                let iter_layout = *iterable_layout;
                let plan = *into_iter;
                let iter_vm_layout = self.layouts().get(iter_layout);
                let mut iter_scratch = ScratchSlot::new(
                    iter_vm_layout.size as usize,
                    usize::from(iter_vm_layout.align),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let frame_depth = self.state.frames.len() as u16;
                loop {
                    if let Some(inner) = current_inner.as_mut() {
                        let has =
                            unsafe { self.advance_lazy_source(inner, dst_ptr, dst_layout, span)? };
                        if has {
                            return Ok(true);
                        }
                        *current_inner = None;
                    }
                    self.tick_step(span)?;
                    let has_outer = unsafe {
                        self.advance_lazy_source(
                            &mut adapter.source,
                            iter_scratch.as_mut_ptr(),
                            iter_layout,
                            span,
                        )?
                    };
                    if !has_outer {
                        return Ok(false);
                    }
                    let inner_source = unsafe {
                        self.convert_raw_into_lazy_source(
                            iter_scratch.as_mut_ptr(),
                            iter_layout,
                            frame_depth,
                            plan,
                            span,
                        )?
                    };
                    *current_inner = Some(Box::new(inner_source));
                }
            }
            VmLazyKind::TakeWhile {
                func,
                ref_layout,
                done,
            } => {
                if *done {
                    return Ok(false);
                }
                let resolved_ref_layout = match *ref_layout {
                    Some(id) => id,
                    None => {
                        let fn_idx = func.0.function;
                        let plan = &self.linked.frame_plans[fn_idx];
                        let bound_count = usize::from(func.0.bound_receiver.is_some());
                        plan.local_slots[plan.capture_count + bound_count].layout_id
                    }
                };
                let vm_layout = self.layouts().get(dst_layout);
                let item_size = vm_layout.size as usize;
                let mut scratch = ScratchSlot::new(item_size, usize::from(vm_layout.align))
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let has = unsafe {
                    self.advance_lazy_source(
                        &mut adapter.source,
                        scratch.as_mut_ptr(),
                        dst_layout,
                        span,
                    )?
                };
                if !has {
                    *done = true;
                    return Ok(false);
                }
                let callee_depth = self.state.frames.len() as u16;
                let header = BorrowHeader::with_coarse(callee_depth, 0, false);
                let arg_ref = match unsafe {
                    VmRef::new_stack(NonNull::new_unchecked(scratch.as_mut_ptr()), &header, false)
                } {
                    Ok(r) => r,
                    Err(msg) => {
                        unsafe {
                            raw_ops::drop_fully_initialized(
                                scratch.as_mut_ptr(),
                                dst_layout,
                                self.layouts(),
                            );
                        }
                        return Err(BytecodeError::new(msg, span));
                    }
                };
                let mut keep = false;
                let callable_ptr: *const u8 = (func as *const VmCallable).cast::<u8>();
                let call_res = unsafe {
                    self.call_callable_raw(
                        callable_ptr,
                        &[((&arg_ref as *const VmRef).cast::<u8>(), resolved_ref_layout)],
                        (&mut keep as *mut bool).cast::<u8>(),
                        span,
                    )
                };
                if let Err(err) = call_res {
                    unsafe {
                        raw_ops::drop_fully_initialized(
                            scratch.as_mut_ptr(),
                            dst_layout,
                            self.layouts(),
                        );
                    }
                    return Err(err);
                }
                if keep {
                    if item_size > 0 {
                        unsafe {
                            ptr::copy_nonoverlapping(scratch.as_mut_ptr(), dst_ptr, item_size);
                        }
                    }
                    Ok(true)
                } else {
                    unsafe {
                        raw_ops::drop_fully_initialized(
                            scratch.as_mut_ptr(),
                            dst_layout,
                            self.layouts(),
                        );
                    }
                    *done = true;
                    Ok(false)
                }
            }
            VmLazyKind::SkipWhile {
                func,
                ref_layout,
                skipping,
            } => {
                if !*skipping {
                    return unsafe {
                        self.advance_lazy_source(&mut adapter.source, dst_ptr, dst_layout, span)
                    };
                }
                let resolved_ref_layout = match *ref_layout {
                    Some(id) => id,
                    None => {
                        let fn_idx = func.0.function;
                        let plan = &self.linked.frame_plans[fn_idx];
                        let bound_count = usize::from(func.0.bound_receiver.is_some());
                        plan.local_slots[plan.capture_count + bound_count].layout_id
                    }
                };
                let vm_layout = self.layouts().get(dst_layout);
                let item_size = vm_layout.size as usize;
                let mut scratch = ScratchSlot::new(item_size, usize::from(vm_layout.align))
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                loop {
                    self.tick_step(span)?;
                    let has = unsafe {
                        self.advance_lazy_source(
                            &mut adapter.source,
                            scratch.as_mut_ptr(),
                            dst_layout,
                            span,
                        )?
                    };
                    if !has {
                        *skipping = false;
                        return Ok(false);
                    }
                    let callee_depth = self.state.frames.len() as u16;
                    let header = BorrowHeader::with_coarse(callee_depth, 0, false);
                    let arg_ref = match unsafe {
                        VmRef::new_stack(
                            NonNull::new_unchecked(scratch.as_mut_ptr()),
                            &header,
                            false,
                        )
                    } {
                        Ok(r) => r,
                        Err(msg) => {
                            unsafe {
                                raw_ops::drop_fully_initialized(
                                    scratch.as_mut_ptr(),
                                    dst_layout,
                                    self.layouts(),
                                );
                            }
                            return Err(BytecodeError::new(msg, span));
                        }
                    };
                    let mut skip = false;
                    let callable_ptr: *const u8 = (func as *const VmCallable).cast::<u8>();
                    let call_res = unsafe {
                        self.call_callable_raw(
                            callable_ptr,
                            &[((&arg_ref as *const VmRef).cast::<u8>(), resolved_ref_layout)],
                            (&mut skip as *mut bool).cast::<u8>(),
                            span,
                        )
                    };
                    if let Err(err) = call_res {
                        unsafe {
                            raw_ops::drop_fully_initialized(
                                scratch.as_mut_ptr(),
                                dst_layout,
                                self.layouts(),
                            );
                        }
                        return Err(err);
                    }
                    if !skip {
                        *skipping = false;
                        if item_size > 0 {
                            unsafe {
                                ptr::copy_nonoverlapping(scratch.as_mut_ptr(), dst_ptr, item_size);
                            }
                        }
                        return Ok(true);
                    }
                    unsafe {
                        raw_ops::drop_fully_initialized(
                            scratch.as_mut_ptr(),
                            dst_layout,
                            self.layouts(),
                        );
                    }
                }
            }
            VmLazyKind::Copied { ref_layout } => {
                let ref_layout = *ref_layout;
                let ref_vm_layout = self.layouts().get(ref_layout);
                let mut ref_scratch = ScratchSlot::new(
                    ref_vm_layout.size as usize,
                    usize::from(ref_vm_layout.align),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let has = unsafe {
                    self.advance_lazy_source(
                        &mut adapter.source,
                        ref_scratch.as_mut_ptr(),
                        ref_layout,
                        span,
                    )?
                };
                if !has {
                    return Ok(false);
                }
                let vm_ref = unsafe { &*ref_scratch.as_mut_ptr().cast::<VmRef>() };
                let result = if vm_ref.is_mutable() {
                    Err(BytecodeError::new(
                        "copied requires an immutable reference &T",
                        span,
                    ))
                } else if let VmRefKind::Dynamic(guard) = vm_ref.kind() {
                    let copied = unsafe { &*guard }
                        .reference
                        .read()
                        .map_err(|msg| BytecodeError::new(msg, span));
                    copied.and_then(|val| unsafe {
                        bridge::value_to_slot(val, dst_ptr, dst_layout, self.linked)
                            .map_err(|msg| BytecodeError::new(msg, span))
                    })
                } else {
                    let target = vm_ref.target.as_ptr() as *const u8;
                    unsafe {
                        raw_ops::copy_in_place(target, dst_ptr, dst_layout, self.layouts())
                            .map_err(|msg| BytecodeError::new(msg, span))
                    }
                };
                unsafe {
                    raw_ops::drop_fully_initialized(
                        ref_scratch.as_mut_ptr(),
                        ref_layout,
                        self.layouts(),
                    );
                }
                result.map(|()| true)
            }
            VmLazyKind::Cloned { ref_layout, clone } => {
                let ref_layout = *ref_layout;
                let ref_vm_layout = self.layouts().get(ref_layout);
                let mut ref_scratch = ScratchSlot::new(
                    ref_vm_layout.size as usize,
                    usize::from(ref_vm_layout.align),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let has = unsafe {
                    self.advance_lazy_source(
                        &mut adapter.source,
                        ref_scratch.as_mut_ptr(),
                        ref_layout,
                        span,
                    )?
                };
                if !has {
                    return Ok(false);
                }
                let vm_ref = unsafe { &*ref_scratch.as_mut_ptr().cast::<VmRef>() };
                let result = if vm_ref.is_mutable() {
                    Err(BytecodeError::new(
                        "cloned requires an immutable reference &T",
                        span,
                    ))
                } else if let VmRefKind::Dynamic(guard) = vm_ref.kind() {
                    let ref_val = Value::from_reference(Rc::clone(&unsafe { &*guard }.reference));
                    let declarations = Rc::clone(&self.linked.native_context);
                    let mut callbacks = VmNativeCallbacks { vm: self, span };
                    let cloned = rils_execution::runtime_builtins::clone_with_callbacks(
                        &ref_val,
                        &declarations,
                        &mut callbacks,
                    )
                    .map_err(|err| match err {
                        rils_execution::runtime_builtins::NativeCallError::Bridge(msg) => {
                            BytecodeError::new(msg, span)
                        }
                        rils_execution::runtime_builtins::NativeCallError::Callback(err) => err,
                    });
                    cloned.and_then(|val| unsafe {
                        bridge::value_to_slot(val, dst_ptr, dst_layout, self.linked)
                            .map_err(|msg| BytecodeError::new(msg, span))
                    })
                } else {
                    let target = vm_ref.target.as_ptr() as *const u8;
                    let clone_plan = clone.clone();
                    unsafe { clone_plan.clone_raw(self, target, dst_ptr, span) }
                };
                unsafe {
                    raw_ops::drop_fully_initialized(
                        ref_scratch.as_mut_ptr(),
                        ref_layout,
                        self.layouts(),
                    );
                }
                result.map(|()| true)
            }
            _ => unreachable!("core lazy variants handled in advance_lazy_adapter"),
        }
    }

    fn tick_step(&mut self, span: Span) -> Result<(), BytecodeError> {
        let next_steps = self.state.steps + 1;
        if next_steps > self.state.max_steps {
            return Err(BytecodeError::new(
                format!(
                    "bytecode execution exceeded the {} step limit",
                    self.state.max_steps
                ),
                span,
            ));
        }
        self.state.steps = next_steps;
        Ok(())
    }
}

pub(super) fn check_source_ref_escape(
    source: &VmLazySource,
    max_allowed_depth: u16,
    layouts: &LayoutTable,
) -> Result<(), &'static str> {
    match source {
        VmLazySource::Cursor(cursor) => cursor.check_ref_escape(max_allowed_depth, layouts),
        VmLazySource::Script { storage, .. } => unsafe {
            raw_ops::check_no_ref_escape(
                storage.data.as_ptr(),
                storage.layout_id,
                max_allowed_depth,
                layouts,
            )
        },
        VmLazySource::Dynamic(val) => raw_ops::check_value_ref_escape_pub(val, max_allowed_depth),
    }
}

pub(super) fn check_callable_ref_escape(
    func: &VmCallable,
    max_allowed_depth: u16,
    layouts: &LayoutTable,
) -> Result<(), &'static str> {
    if let Some(recv) = &func.0.bound_receiver {
        unsafe {
            raw_ops::check_no_ref_escape(
                recv.data.as_ptr(),
                recv.layout_id,
                max_allowed_depth,
                layouts,
            )?;
        }
    }
    Ok(())
}

pub(super) fn extra_kind_check_ref_escape(
    kind: &VmLazyKind,
    max_allowed_depth: u16,
    layouts: &LayoutTable,
) -> Result<(), &'static str> {
    match kind {
        VmLazyKind::Zip { second, .. } | VmLazyKind::Chain { second, .. } => {
            check_source_ref_escape(second, max_allowed_depth, layouts)
        }
        VmLazyKind::FlatMap {
            func,
            current_inner,
            ..
        } => {
            check_callable_ref_escape(func, max_allowed_depth, layouts)?;
            if let Some(inner) = current_inner {
                check_source_ref_escape(inner, max_allowed_depth, layouts)?;
            }
            Ok(())
        }
        VmLazyKind::Flatten { current_inner, .. } => {
            if let Some(inner) = current_inner {
                check_source_ref_escape(inner, max_allowed_depth, layouts)?;
            }
            Ok(())
        }
        VmLazyKind::TakeWhile { func, .. } | VmLazyKind::SkipWhile { func, .. } => {
            check_callable_ref_escape(func, max_allowed_depth, layouts)
        }
        VmLazyKind::Copied { .. } | VmLazyKind::Cloned { .. } => Ok(()),
        _ => Ok(()),
    }
}

pub(super) fn extra_kind_to_value(
    kind: VmLazyKind,
    item_ty: &Type,
    linked: &Rc<crate::image::instance::LinkedBytecodeInner>,
) -> Result<LazyKind, String> {
    match kind {
        VmLazyKind::Zip {
            second,
            right_layout,
            ..
        } => {
            let right_ty = linked.layout_table.get(right_layout).ty.clone();
            let second = lazy_source_to_value(*second, &right_ty, linked)?;
            Ok(LazyKind::Zip {
                second: Box::new(second),
            })
        }
        VmLazyKind::Chain { first_done, second } => {
            let second = lazy_source_to_value(*second, item_ty, linked)?;
            Ok(LazyKind::Chain {
                first_done,
                second: Box::new(second),
            })
        }
        VmLazyKind::FlatMap {
            func,
            current_inner,
            ..
        } => {
            let current_inner = match current_inner {
                Some(inner) => Some(Box::new(lazy_source_to_value(*inner, item_ty, linked)?)),
                None => None,
            };
            Ok(LazyKind::FlatMap {
                func: Value::from_callable(Rc::clone(&func.0)),
                current_inner,
            })
        }
        VmLazyKind::Flatten { current_inner, .. } => {
            let current_inner = match current_inner {
                Some(inner) => Some(Box::new(lazy_source_to_value(*inner, item_ty, linked)?)),
                None => None,
            };
            Ok(LazyKind::Flatten { current_inner })
        }
        VmLazyKind::TakeWhile { func, done, .. } => Ok(LazyKind::TakeWhile {
            func: Value::from_callable(Rc::clone(&func.0)),
            done,
        }),
        VmLazyKind::SkipWhile { func, skipping, .. } => Ok(LazyKind::SkipWhile {
            func: Value::from_callable(Rc::clone(&func.0)),
            skipping,
        }),
        VmLazyKind::Copied { .. } => Ok(LazyKind::Copied),
        VmLazyKind::Cloned { .. } => Ok(LazyKind::Cloned),
        _ => unreachable!("core lazy variants handled in lazy_adapter_to_value"),
    }
}

pub(super) fn extra_inner_item_type(
    kind: &VmLazyKind,
    item_ty: &Type,
    linked: &Rc<crate::image::instance::LinkedBytecodeInner>,
) -> Option<Type> {
    match kind {
        VmLazyKind::Zip { left_layout, .. } => {
            Some(linked.layout_table.get(*left_layout).ty.clone())
        }
        VmLazyKind::Chain { .. } | VmLazyKind::TakeWhile { .. } | VmLazyKind::SkipWhile { .. } => {
            Some(item_ty.clone())
        }
        VmLazyKind::FlatMap {
            inner_item_layout, ..
        } => Some(linked.layout_table.get(*inner_item_layout).ty.clone()),
        VmLazyKind::Flatten {
            iterable_layout, ..
        } => Some(linked.layout_table.get(*iterable_layout).ty.clone()),
        VmLazyKind::Copied { ref_layout } | VmLazyKind::Cloned { ref_layout, .. } => {
            Some(linked.layout_table.get(*ref_layout).ty.clone())
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn _assert_lazy_source_type(_: &LazySource) {}
