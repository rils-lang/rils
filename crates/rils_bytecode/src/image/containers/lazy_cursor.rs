//! Zero-boxing re-entrant lazy iterator adapters for [`VmCursor`].
use std::{
    alloc::{Layout, alloc, dealloc},
    ptr::{self, NonNull},
    rc::Rc,
};

use rils_execution::{
    runtime_builtins::{NativeCallError, NativeCallbacks},
    value::Value,
};
use rils_native::LayoutId;

use crate::{
    image::{
        BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind,
        borrow::{BorrowHeader, HeapTempGuard, VmCallable, VmRef},
        bridge::{self, SlotReadMode},
        raw_ops,
    },
    types::Type,
};

use super::{VmCursor, VmCursorState, key_ops::CloneDispatch};

mod adapters;
pub(in crate::image) use adapters::{
    VmIntoIterPlan, resolve_into_iter_plan, resolve_lazy_source_layout,
};

pub(in crate::image) struct VmLazyAdapter {
    pub(in crate::image) source: VmLazySource,
    pub(in crate::image) kind: VmLazyKind,
}

pub(in crate::image) enum VmLazySource {
    /// Another `VmCursor` (`Iter<T>`, `*IntoIter`, or nested lazy adapter).
    Cursor(VmCursor),
    /// A user-defined `struct` implementing `Iterator`, stored in raw heap memory with drop flags.
    Script {
        storage: Rc<HeapTempGuard>,
        next_function: usize,
        ref_layout: LayoutId,
        option_layout: LayoutId,
        item_offset: u32,
    },
    /// Fallback for `Range<T>` or any `Value`-backed iterator.
    Dynamic(Value),
}

pub(in crate::image) enum VmLazyKind {
    Take {
        remaining: usize,
    },
    Skip {
        remaining: usize,
        item_layout: LayoutId,
    },
    Enumerate {
        index: usize,
    },
    Map {
        func: VmCallable,
        inner_item_layout: LayoutId,
    },
    Filter {
        func: VmCallable,
        ref_layout: Option<LayoutId>,
    },
    FilterMap {
        func: VmCallable,
        inner_item_layout: LayoutId,
        opt_layout: Option<LayoutId>,
        opt_item_offset: u32,
    },
    Zip {
        second: Box<VmLazySource>,
        left_offset: u32,
        right_offset: u32,
        left_layout: LayoutId,
        right_layout: LayoutId,
    },
    Chain {
        first_done: bool,
        second: Box<VmLazySource>,
    },
    FlatMap {
        func: VmCallable,
        inner_item_layout: LayoutId,
        iterable_layout: LayoutId,
        into_iter: VmIntoIterPlan,
        current_inner: Option<Box<VmLazySource>>,
    },
    Flatten {
        iterable_layout: LayoutId,
        into_iter: VmIntoIterPlan,
        current_inner: Option<Box<VmLazySource>>,
    },
    TakeWhile {
        func: VmCallable,
        ref_layout: Option<LayoutId>,
        done: bool,
    },
    SkipWhile {
        func: VmCallable,
        ref_layout: Option<LayoutId>,
        skipping: bool,
    },
    Copied {
        ref_layout: LayoutId,
    },
    Cloned {
        ref_layout: LayoutId,
        clone: Box<CloneDispatch>,
    },
}

struct ScratchSlot {
    inline: [u128; 4],
    heap: Option<(NonNull<u8>, Layout)>,
}

impl ScratchSlot {
    fn new(size: usize, align: usize) -> Result<Self, &'static str> {
        let align = align.max(1);
        if size <= 64 && align <= 16 {
            return Ok(Self {
                inline: [0u128; 4],
                heap: None,
            });
        }
        let layout = Layout::from_size_align(size.max(1), align).map_err(|_| "invalid layout")?;
        let raw = unsafe { alloc(layout) };
        let ptr = NonNull::new(raw).ok_or("scratch slot allocation failed")?;
        Ok(Self {
            inline: [0u128; 4],
            heap: Some((ptr, layout)),
        })
    }

    #[inline]
    fn as_mut_ptr(&mut self) -> *mut u8 {
        match self.heap {
            Some((ptr, _)) => ptr.as_ptr(),
            None => self.inline.as_mut_ptr().cast::<u8>(),
        }
    }
}

impl Drop for ScratchSlot {
    fn drop(&mut self) {
        if let Some((ptr, layout)) = self.heap {
            unsafe { dealloc(ptr.as_ptr(), layout) };
        }
    }
}

impl VmLazyAdapter {
    pub(in crate::image) fn empty_dummy() -> Self {
        Self {
            source: VmLazySource::Dynamic(Value::from(rils_execution::value::native_unit())),
            kind: VmLazyKind::Take { remaining: 0 },
        }
    }

    pub(in crate::image) fn check_ref_escape(
        &self,
        max_allowed_depth: u16,
        layouts: &LayoutTable,
    ) -> Result<(), &'static str> {
        adapters::check_source_ref_escape(&self.source, max_allowed_depth, layouts)?;
        match &self.kind {
            VmLazyKind::Map { func, .. }
            | VmLazyKind::Filter { func, .. }
            | VmLazyKind::FilterMap { func, .. } => {
                adapters::check_callable_ref_escape(func, max_allowed_depth, layouts)?;
            }
            VmLazyKind::Take { .. } | VmLazyKind::Skip { .. } | VmLazyKind::Enumerate { .. } => {}
            other => adapters::extra_kind_check_ref_escape(other, max_allowed_depth, layouts)?,
        }
        Ok(())
    }
}

struct VmNativeCallbacks<'a, 'vm> {
    vm: &'a mut VirtualMachine<'vm>,
    span: Span,
}

impl NativeCallbacks<BytecodeError> for VmNativeCallbacks<'_, '_> {
    fn invoke(&mut self, callable: &Value, arguments: Vec<Value>) -> Result<Value, BytecodeError> {
        self.vm
            .invoke_native_callback(callable, arguments, self.span)
    }

    fn invoke_trait(
        &mut self,
        receiver: &Value,
        trait_type: &Type,
        method: &str,
        arguments: Vec<Value>,
    ) -> Result<Option<Value>, BytecodeError> {
        self.vm
            .invoke_context_trait(receiver, trait_type, method, arguments, self.span)
    }

    fn invoke_owned_trait(
        &mut self,
        receiver: Value,
        trait_type: &Type,
        method: &str,
        arguments: Vec<Value>,
    ) -> Result<Option<Value>, BytecodeError> {
        self.vm
            .invoke_owned_context_trait(receiver, trait_type, method, arguments, self.span)
    }
}

impl VirtualMachine<'_> {
    /// Advances any [`VmCursor`] (including lazy adapters and dynamic script cursors), writing the
    /// yielded item directly into uninitialized `dst_ptr` matching `dst_layout`.
    ///
    /// # Safety
    /// `dst_ptr` must point to properly aligned uninitialized storage matching `dst_layout`.
    pub(in crate::image) unsafe fn advance_cursor_into_slot(
        &mut self,
        cursor: &mut VmCursor,
        dst_ptr: *mut u8,
        dst_layout: LayoutId,
        span: Span,
    ) -> Result<bool, BytecodeError> {
        match &mut cursor.0 {
            VmCursorState::Lazy(adapter) => {
                let mut adapter_box = std::mem::replace(
                    adapter,
                    Box::new(VmLazyAdapter {
                        source: VmLazySource::Dynamic(Value::from(
                            rils_execution::value::native_unit(),
                        )),
                        kind: VmLazyKind::Take { remaining: 0 },
                    }),
                );
                let result = unsafe {
                    self.advance_lazy_adapter(&mut adapter_box, dst_ptr, dst_layout, span)
                };
                if let VmCursorState::Lazy(slot) = &mut cursor.0 {
                    *slot = adapter_box;
                }
                result
            }
            VmCursorState::Dynamic(iter_val) => {
                if let Value::Native(object) = iter_val.as_ref()
                    && object
                        .with::<rils_execution::value::NativeCursor, _>(
                            rils_execution::value::NativeCursor::is_lazy,
                        )
                        .unwrap_or(false)
                {
                    let obj = object.clone();
                    let declarations = self.linked.native_context.clone();
                    let mut callbacks = VmNativeCallbacks { vm: self, span };
                    let mut out = None;
                    obj.with_mut::<rils_execution::value::NativeCursor, _>(|native_cursor| {
                        out = Some(
                            native_cursor.next_value_with_callbacks(&declarations, &mut callbacks),
                        );
                    })
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                    let item = out.expect("native cursor ran").map_err(|err| match err {
                        NativeCallError::Bridge(msg) => BytecodeError::new(msg, span),
                        NativeCallError::Callback(err) => err,
                    })?;
                    return match item {
                        Some(val) => {
                            unsafe {
                                bridge::value_to_slot(val, dst_ptr, dst_layout, self.linked)
                                    .map_err(|msg| BytecodeError::new(msg, span))?;
                            }
                            Ok(true)
                        }
                        None => Ok(false),
                    };
                }
                unsafe { cursor.next_into_slot(dst_ptr, dst_layout, self.linked) }
                    .map_err(|msg| BytecodeError::new(msg, span))
            }
            _ => unsafe { cursor.next_into_slot(dst_ptr, dst_layout, self.linked) }
                .map_err(|msg| BytecodeError::new(msg, span)),
        }
    }

    pub(in crate::image) unsafe fn advance_lazy_source(
        &mut self,
        source: &mut VmLazySource,
        dst_ptr: *mut u8,
        dst_layout: LayoutId,
        span: Span,
    ) -> Result<bool, BytecodeError> {
        match source {
            VmLazySource::Cursor(cursor) => unsafe {
                self.advance_cursor_into_slot(cursor, dst_ptr, dst_layout, span)
            },
            VmLazySource::Script {
                storage,
                next_function,
                ref_layout,
                option_layout,
                item_offset,
            } => {
                let opt_vm_layout = self.layouts().get(*option_layout);
                let mut opt_scratch = ScratchSlot::new(
                    opt_vm_layout.size as usize,
                    usize::from(opt_vm_layout.align),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let opt_ptr = opt_scratch.as_mut_ptr();
                let mut_ref = VmRef::new_heap_temp(storage.data, Rc::clone(storage), true);
                let ref_ptr: *const u8 = (&mut_ref as *const VmRef).cast::<u8>();
                // Ownership of `mut_ref` transfers to `call_fn_raw`; avoid dropping it here.
                unsafe {
                    self.call_fn_raw(
                        *next_function,
                        &[(ref_ptr, *ref_layout)],
                        &[],
                        opt_ptr,
                        span,
                    )?;
                }
                let tag = unsafe { *opt_ptr };
                if tag == 1 {
                    let item_size = self.layouts().get(dst_layout).size as usize;
                    if item_size > 0 {
                        unsafe {
                            ptr::copy_nonoverlapping(
                                opt_ptr.add(*item_offset as usize),
                                dst_ptr,
                                item_size,
                            );
                        }
                    }
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            VmLazySource::Dynamic(iter_val) => {
                let next_item = rils_execution::iteration::next_builtin(iter_val)
                    .ok_or_else(|| {
                        BytecodeError::new(
                            format!("{} is not an iterator", iter_val.type_name()),
                            span,
                        )
                    })?
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                match next_item {
                    Some(val) => {
                        unsafe {
                            bridge::value_to_slot(val, dst_ptr, dst_layout, self.linked)
                                .map_err(|msg| BytecodeError::new(msg, span))?;
                        }
                        Ok(true)
                    }
                    None => Ok(false),
                }
            }
        }
    }

    unsafe fn advance_lazy_adapter(
        &mut self,
        adapter: &mut VmLazyAdapter,
        dst_ptr: *mut u8,
        dst_layout: LayoutId,
        span: Span,
    ) -> Result<bool, BytecodeError> {
        match &mut adapter.kind {
            VmLazyKind::Take { remaining } => {
                if *remaining == 0 {
                    return Ok(false);
                }
                let has = unsafe {
                    self.advance_lazy_source(&mut adapter.source, dst_ptr, dst_layout, span)?
                };
                if has {
                    *remaining -= 1;
                }
                Ok(has)
            }
            VmLazyKind::Skip {
                remaining,
                item_layout,
            } => {
                let item_layout = *item_layout;
                if *remaining > 0 {
                    let vm_layout = self.layouts().get(item_layout);
                    let mut scratch =
                        ScratchSlot::new(vm_layout.size as usize, usize::from(vm_layout.align))
                            .map_err(|msg| BytecodeError::new(msg, span))?;
                    while *remaining > 0 {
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
                        let has = unsafe {
                            self.advance_lazy_source(
                                &mut adapter.source,
                                scratch.as_mut_ptr(),
                                item_layout,
                                span,
                            )?
                        };
                        if !has {
                            *remaining = 0;
                            return Ok(false);
                        }
                        unsafe {
                            raw_ops::drop_fully_initialized(
                                scratch.as_mut_ptr(),
                                item_layout,
                                self.layouts(),
                            );
                        }
                        *remaining -= 1;
                    }
                }
                unsafe { self.advance_lazy_source(&mut adapter.source, dst_ptr, dst_layout, span) }
            }
            VmLazyKind::Enumerate { index } => {
                let (index_offset, value_offset, inner_item_layout) = {
                    let VmLayoutKind::Tuple { fields, .. } = &self.layouts().get(dst_layout).kind
                    else {
                        return Err(BytecodeError::new(
                            "enumerate expects tuple destination layout",
                            span,
                        ));
                    };
                    if fields.len() != 2 {
                        return Err(BytecodeError::new(
                            "enumerate expects 2-tuple destination layout",
                            span,
                        ));
                    }
                    (
                        fields[0].offset as usize,
                        fields[1].offset as usize,
                        fields[1].layout_id,
                    )
                };
                let has = unsafe {
                    self.advance_lazy_source(
                        &mut adapter.source,
                        dst_ptr.add(value_offset),
                        inner_item_layout,
                        span,
                    )?
                };
                if !has {
                    return Ok(false);
                }
                let current = *index;
                *index = index
                    .checked_add(1)
                    .ok_or_else(|| BytecodeError::new("enumerate index overflow", span))?;
                unsafe {
                    ptr::write(dst_ptr.add(index_offset).cast::<usize>(), current);
                }
                Ok(true)
            }
            VmLazyKind::Map {
                func,
                inner_item_layout,
            } => {
                let inner_layout = *inner_item_layout;
                let vm_layout = self.layouts().get(inner_layout);
                let mut scratch =
                    ScratchSlot::new(vm_layout.size as usize, usize::from(vm_layout.align))
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                let has = unsafe {
                    self.advance_lazy_source(
                        &mut adapter.source,
                        scratch.as_mut_ptr(),
                        inner_layout,
                        span,
                    )?
                };
                if !has {
                    return Ok(false);
                }
                let callable_ptr: *const u8 = (func as *const VmCallable).cast::<u8>();
                unsafe {
                    self.call_callable_raw(
                        callable_ptr,
                        &[(scratch.as_mut_ptr() as *const u8, inner_layout)],
                        dst_ptr,
                        span,
                    )?;
                }
                Ok(true)
            }
            VmLazyKind::Filter { func, ref_layout } => {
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
                    let has = unsafe {
                        self.advance_lazy_source(
                            &mut adapter.source,
                            scratch.as_mut_ptr(),
                            dst_layout,
                            span,
                        )?
                    };
                    if !has {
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
            VmLazyKind::FilterMap {
                func,
                inner_item_layout,
                opt_layout,
                opt_item_offset,
            } => {
                let inner_layout = *inner_item_layout;
                let (resolved_opt_layout, resolved_item_offset) = match *opt_layout {
                    Some(id) => (id, *opt_item_offset),
                    None => {
                        let fn_idx = func.0.function;
                        let ret_id = self.linked.frame_plans[fn_idx].return_layout;
                        let VmLayoutKind::Option { item_offset, .. } =
                            self.layouts().get(ret_id).kind
                        else {
                            return Err(BytecodeError::new(
                                "filter_map transform must return Option",
                                span,
                            ));
                        };
                        (ret_id, item_offset)
                    }
                };
                let inner_vm_layout = self.layouts().get(inner_layout);
                let mut in_scratch = ScratchSlot::new(
                    inner_vm_layout.size as usize,
                    usize::from(inner_vm_layout.align),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let opt_vm_layout = self.layouts().get(resolved_opt_layout);
                let mut opt_scratch = ScratchSlot::new(
                    opt_vm_layout.size as usize,
                    usize::from(opt_vm_layout.align),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let out_size = self.layouts().get(dst_layout).size as usize;
                loop {
                    let has = unsafe {
                        self.advance_lazy_source(
                            &mut adapter.source,
                            in_scratch.as_mut_ptr(),
                            inner_layout,
                            span,
                        )?
                    };
                    if !has {
                        return Ok(false);
                    }
                    let callable_ptr: *const u8 = (func as *const VmCallable).cast::<u8>();
                    unsafe {
                        self.call_callable_raw(
                            callable_ptr,
                            &[(in_scratch.as_mut_ptr() as *const u8, inner_layout)],
                            opt_scratch.as_mut_ptr(),
                            span,
                        )?;
                    }
                    let tag = unsafe { *opt_scratch.as_mut_ptr() };
                    if tag == 1 {
                        if out_size > 0 {
                            unsafe {
                                ptr::copy_nonoverlapping(
                                    opt_scratch.as_mut_ptr().add(resolved_item_offset as usize),
                                    dst_ptr,
                                    out_size,
                                );
                            }
                        }
                        return Ok(true);
                    }
                }
            }
            _ => unsafe { self.advance_extra_lazy_adapter(adapter, dst_ptr, dst_layout, span) },
        }
    }
}

pub(super) fn lazy_source_to_value(
    source: VmLazySource,
    inner_item_ty: &Type,
    linked: &Rc<crate::image::instance::LinkedBytecodeInner>,
) -> Result<rils_execution::value::LazySource, String> {
    use rils_execution::value::{BytecodeIteratorValue, LazySource};
    use std::cell::RefCell;

    match source {
        VmLazySource::Cursor(mut inner_cursor) => {
            let inner_val = match &mut inner_cursor.0 {
                VmCursorState::Lazy(inner_adapter) => {
                    let taken =
                        std::mem::replace(inner_adapter, Box::new(VmLazyAdapter::empty_dummy()));
                    let inner_ty = rils_stdlib::stdlib::iterator::iter_type(inner_item_ty.clone());
                    lazy_adapter_to_value(*taken, &inner_ty, linked)?
                }
                VmCursorState::Dynamic(val) => val.as_ref().clone(),
                _ => {
                    let inner_ty = rils_stdlib::stdlib::iterator::iter_type(inner_item_ty.clone());
                    let inner_layout = linked
                        .layout_table
                        .layout_id(&inner_ty)
                        .ok_or_else(|| format!("missing layout for {inner_ty}"))?;
                    let ptr: *const u8 = (&mut inner_cursor as *mut VmCursor).cast::<u8>();
                    let val = unsafe {
                        bridge::slot_to_value_mode(ptr, inner_layout, SlotReadMode::Move, linked)?
                    };
                    std::mem::forget(inner_cursor);
                    val
                }
            };
            Ok(match inner_val {
                Value::Native(object) => LazySource::CursorObject(object),
                other => LazySource::Builtin(other),
            })
        }
        VmLazySource::Script {
            storage,
            next_function,
            ..
        } => {
            let val = unsafe {
                bridge::slot_to_value_mode(
                    storage.data.as_ptr(),
                    storage.layout_id,
                    SlotReadMode::Snapshot,
                    linked,
                )?
            };
            let slot = Rc::new(RefCell::new(
                rils_execution::environment::StorageSlot::uninitialized(true),
            ));
            slot.borrow_mut().initialize(val);
            let bc_iter = Value::from_bytecode_iterator(BytecodeIteratorValue {
                storage: slot,
                next_function,
            });
            let wrap = Rc::new(RefCell::new(
                rils_execution::environment::StorageSlot::uninitialized(true),
            ));
            wrap.borrow_mut().initialize(bc_iter);
            Ok(LazySource::Script {
                storage: wrap,
                next_fn: None,
            })
        }
        VmLazySource::Dynamic(val) => Ok(LazySource::Builtin(val)),
    }
}

/// Lazily converts a [`VmLazyAdapter`] crossing the `Value` bridge into a `NativeCursor::Lazy`
/// without eagerly evaluating any elements.
pub(in crate::image) fn lazy_adapter_to_value(
    adapter: VmLazyAdapter,
    iter_ty: &Type,
    linked: &Rc<crate::image::instance::LinkedBytecodeInner>,
) -> Result<Value, String> {
    use rils_execution::value::{LazyAdapter, LazyKind, NativeCursor};

    let item_ty = match iter_ty {
        Type::Named { name, arguments }
            if matches!(name.as_str(), "Iter" | "core::iter::Iter") && arguments.len() == 1 =>
        {
            arguments[0].clone()
        }
        _ => return Err(format!("expected Iter<T> type, found {iter_ty}")),
    };

    let inner_item_ty = match &adapter.kind {
        VmLazyKind::Take { .. } | VmLazyKind::Filter { .. } => item_ty.clone(),
        VmLazyKind::Skip { item_layout, .. }
        | VmLazyKind::Map {
            inner_item_layout: item_layout,
            ..
        }
        | VmLazyKind::FilterMap {
            inner_item_layout: item_layout,
            ..
        } => linked.layout_table.get(*item_layout).ty.clone(),
        VmLazyKind::Enumerate { .. } => match &item_ty {
            Type::Tuple(fields) if fields.len() == 2 => fields[1].clone(),
            _ => return Err("enumerate expects 2-tuple item type".into()),
        },
        other => adapters::extra_inner_item_type(other, &item_ty, linked)
            .ok_or_else(|| "could not resolve inner item type for lazy adapter".to_owned())?,
    };
    let lazy_source = lazy_source_to_value(adapter.source, &inner_item_ty, linked)?;

    let lazy_kind = match adapter.kind {
        VmLazyKind::Take { remaining } => LazyKind::Take { remaining },
        VmLazyKind::Skip { remaining, .. } => LazyKind::Skip { remaining },
        VmLazyKind::Enumerate { index } => LazyKind::Enumerate { index },
        VmLazyKind::Map { func, .. } => LazyKind::Map {
            func: Value::from_callable(Rc::clone(&func.0)),
        },
        VmLazyKind::Filter { func, .. } => LazyKind::Filter {
            func: Value::from_callable(Rc::clone(&func.0)),
        },
        VmLazyKind::FilterMap { func, .. } => LazyKind::FilterMap {
            func: Value::from_callable(Rc::clone(&func.0)),
        },
        other => adapters::extra_kind_to_value(other, &item_ty, linked)?,
    };

    let native_cursor = NativeCursor::from_lazy_with_context(
        LazyAdapter::new(lazy_source, lazy_kind),
        &item_ty,
        &linked.native_context,
    )?;
    Value::from_cursor(iter_ty.clone(), native_cursor)
}
