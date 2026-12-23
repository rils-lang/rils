//! Tier 2 raw plans for zero-boxing string iterators (`split`, `chars`, `bytes`, `lines`),
//! lazy iterator adapters (`take`, `skip`, `enumerate`, `map`, `filter`, `filter_map`),
//! and cursor `.next()` calls (`Iter::next`, `*IntoIter::next`, `Iterator::next`).

use std::{ptr, rc::Rc};

use rils_execution::value::callable::CallableKind;
use rils_native::LayoutId;

use crate::{
    image::{
        BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
        borrow::{HeapTempGuard, VmCallable, VmStrRef},
        bridge::{self, SlotReadMode},
        containers::{
            SPLIT_EMPTY, SPLIT_SINGLE_BYTE, VmCursor, VmCursorState, VmIntoIterPlan, VmLazyAdapter,
            VmLazyKind, VmLazySource,
            key_ops::{CloneDispatch, OrdDispatch},
            resolve_lazy_source_layout,
        },
        raw_ops,
        vm_op::{DirectLocalBorrow, SlotRef},
    },
    types::{IntegerType, Type},
};

mod adapters;

#[derive(Clone, Copy)]
pub(in crate::image) enum LazySourcePlan {
    Cursor,
    Script {
        next_function: usize,
        ref_layout: LayoutId,
        option_layout: LayoutId,
        item_offset: u32,
    },
    Dynamic,
}

#[derive(Clone)]
pub(in crate::image) enum CursorPlan {
    StrSplit,
    StrRsplit,
    StrSplitWhitespace,
    StrCharIndices {
        idx_offset: u8,
        ch_offset: u8,
    },
    StrMatchIndices {
        idx_offset: u8,
        str_offset: u8,
    },
    StrChars,
    StrBytes,
    StrLines,
    Take {
        source: LazySourcePlan,
    },
    Skip {
        source: LazySourcePlan,
        item_layout: LayoutId,
    },
    Enumerate {
        source: LazySourcePlan,
    },
    Map {
        source: LazySourcePlan,
        inner_item_layout: LayoutId,
    },
    Filter {
        source: LazySourcePlan,
        ref_layout: Option<LayoutId>,
    },
    FilterMap {
        source: LazySourcePlan,
        inner_item_layout: LayoutId,
        opt_layout: Option<LayoutId>,
        opt_item_offset: u32,
    },
    Zip {
        source: LazySourcePlan,
        second: VmIntoIterPlan,
        left_offset: u32,
        right_offset: u32,
        left_layout: LayoutId,
        right_layout: LayoutId,
    },
    Chain {
        source: LazySourcePlan,
        second: VmIntoIterPlan,
    },
    FlatMap {
        source: LazySourcePlan,
        inner_item_layout: LayoutId,
        iterable_layout: LayoutId,
        into_iter: VmIntoIterPlan,
    },
    Flatten {
        source: LazySourcePlan,
        iterable_layout: LayoutId,
        into_iter: VmIntoIterPlan,
    },
    TakeWhile {
        source: LazySourcePlan,
        ref_layout: Option<LayoutId>,
    },
    SkipWhile {
        source: LazySourcePlan,
        ref_layout: Option<LayoutId>,
    },
    Copied {
        source: LazySourcePlan,
        ref_layout: LayoutId,
    },
    Cloned {
        source: LazySourcePlan,
        ref_layout: LayoutId,
        clone: Box<CloneDispatch>,
    },
    MinMax {
        is_max: bool,
        source: LazySourcePlan,
        item_layout: LayoutId,
        opt_item_offset: u32,
        ord: Box<OrdDispatch>,
    },
    Next {
        item_layout: LayoutId,
        item_offset: u32,
        fallback_import: u32,
        may_be_lazy: bool,
    },
}

impl CursorPlan {
    #[inline]
    pub(in crate::image) fn is_non_reentrant(&self) -> bool {
        match self {
            Self::Next {
                may_be_lazy: true, ..
            }
            | Self::MinMax { .. } => false,
            Self::Zip { second, .. } | Self::Chain { second, .. } => second.is_non_reentrant(),
            _ => true,
        }
    }
}

fn is_str_ref(slot: SlotRef, layouts: &LayoutTable) -> bool {
    matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::StrRef)
}

fn resolve_lazy_source(
    arg0: SlotRef,
    layouts: &LayoutTable,
    module: &BytecodeModule,
) -> (LazySourcePlan, Option<LayoutId>) {
    resolve_lazy_source_layout(arg0.layout_id, layouts, module)
}

pub(super) fn callable_param0_and_return(
    arg: SlotRef,
    layouts: &LayoutTable,
) -> Option<(Option<LayoutId>, Option<LayoutId>)> {
    if !matches!(layouts.get(arg.layout_id).kind, VmLayoutKind::Callable) {
        return None;
    }
    let Type::Function {
        parameters,
        return_type,
    } = &layouts.get(arg.layout_id).ty
    else {
        return Some((None, None));
    };
    let param0 = parameters
        .as_ref()
        .and_then(|params| params.first())
        .and_then(|ty| layouts.layout_id(ty));
    let ret = layouts.layout_id(return_type);
    Some((param0, ret))
}

pub(in crate::image) fn link_cursor(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<CursorPlan> {
    if matches!(owner_name, "str" | "Str") {
        if !matches!(
            layouts.get(dst.layout_id).kind,
            VmLayoutKind::VmCursor { .. }
        ) {
            return None;
        }
        return match member_name {
            "split"
                if args.len() == 2
                    && is_str_ref(args[0], layouts)
                    && is_str_ref(args[1], layouts) =>
            {
                Some(CursorPlan::StrSplit)
            }
            "rsplit"
                if args.len() == 2
                    && is_str_ref(args[0], layouts)
                    && is_str_ref(args[1], layouts) =>
            {
                Some(CursorPlan::StrRsplit)
            }
            "split_whitespace" if args.len() == 1 && is_str_ref(args[0], layouts) => {
                Some(CursorPlan::StrSplitWhitespace)
            }
            "char_indices" if args.len() == 1 && is_str_ref(args[0], layouts) => {
                let VmLayoutKind::VmCursor {
                    item_layout: Some(item),
                    ..
                } = layouts.get(dst.layout_id).kind
                else {
                    return None;
                };
                let VmLayoutKind::Tuple { fields, .. } = &layouts.get(item).kind else {
                    return None;
                };
                if fields.len() != 2
                    || !matches!(
                        layouts.get(fields[0].layout_id).kind,
                        VmLayoutKind::Integer(IntegerType::Usize)
                    )
                    || !matches!(layouts.get(fields[1].layout_id).kind, VmLayoutKind::Char)
                {
                    return None;
                }
                let idx_offset = u8::try_from(fields[0].offset).ok()?;
                let ch_offset = u8::try_from(fields[1].offset).ok()?;
                Some(CursorPlan::StrCharIndices {
                    idx_offset,
                    ch_offset,
                })
            }
            "match_indices"
                if args.len() == 2
                    && is_str_ref(args[0], layouts)
                    && is_str_ref(args[1], layouts) =>
            {
                let VmLayoutKind::VmCursor {
                    item_layout: Some(item),
                    ..
                } = layouts.get(dst.layout_id).kind
                else {
                    return None;
                };
                let VmLayoutKind::Tuple { fields, .. } = &layouts.get(item).kind else {
                    return None;
                };
                if fields.len() != 2
                    || !matches!(
                        layouts.get(fields[0].layout_id).kind,
                        VmLayoutKind::Integer(IntegerType::Usize)
                    )
                    || !matches!(layouts.get(fields[1].layout_id).kind, VmLayoutKind::StrRef)
                {
                    return None;
                }
                let idx_offset = u8::try_from(fields[0].offset).ok()?;
                let str_offset = u8::try_from(fields[1].offset).ok()?;
                Some(CursorPlan::StrMatchIndices {
                    idx_offset,
                    str_offset,
                })
            }
            "chars" if args.len() == 1 && is_str_ref(args[0], layouts) => {
                Some(CursorPlan::StrChars)
            }
            "bytes" if args.len() == 1 && is_str_ref(args[0], layouts) => {
                Some(CursorPlan::StrBytes)
            }
            "lines" if args.len() == 1 && is_str_ref(args[0], layouts) => {
                Some(CursorPlan::StrLines)
            }
            _ => None,
        };
    }

    if owner_name == "Iterator"
        && matches!(
            layouts.get(dst.layout_id).kind,
            VmLayoutKind::VmCursor { .. }
        )
    {
        let dst_item_layout = match layouts.get(dst.layout_id).kind {
            VmLayoutKind::VmCursor { item_layout, .. } => item_layout,
            _ => None,
        };
        match member_name {
            "take"
                if args.len() == 2
                    && matches!(
                        layouts.get(args[1].layout_id).kind,
                        VmLayoutKind::Integer(IntegerType::Usize)
                    ) =>
            {
                let (source, _) = resolve_lazy_source(args[0], layouts, module);
                return Some(CursorPlan::Take { source });
            }
            "skip"
                if args.len() == 2
                    && matches!(
                        layouts.get(args[1].layout_id).kind,
                        VmLayoutKind::Integer(IntegerType::Usize)
                    ) =>
            {
                let (source, src_item) = resolve_lazy_source(args[0], layouts, module);
                let item_layout = src_item.or(dst_item_layout)?;
                return Some(CursorPlan::Skip {
                    source,
                    item_layout,
                });
            }
            "enumerate" if args.len() == 1 => {
                let (source, _) = resolve_lazy_source(args[0], layouts, module);
                return Some(CursorPlan::Enumerate { source });
            }
            "map" if args.len() == 2 => {
                let (param0, _) = callable_param0_and_return(args[1], layouts)?;
                let (source, src_item) = resolve_lazy_source(args[0], layouts, module);
                let inner_item_layout = src_item.or(param0)?;
                return Some(CursorPlan::Map {
                    source,
                    inner_item_layout,
                });
            }
            "filter" if args.len() == 2 => {
                let (param0, _) = callable_param0_and_return(args[1], layouts)?;
                let (source, _) = resolve_lazy_source(args[0], layouts, module);
                return Some(CursorPlan::Filter {
                    source,
                    ref_layout: param0,
                });
            }
            "filter_map" if args.len() == 2 => {
                let (param0, ret) = callable_param0_and_return(args[1], layouts)?;
                let (source, src_item) = resolve_lazy_source(args[0], layouts, module);
                let inner_item_layout = src_item.or(param0)?;
                let (opt_layout, opt_item_offset) = match ret {
                    Some(opt_id) => match layouts.get(opt_id).kind {
                        VmLayoutKind::Option { item_offset, .. } => (Some(opt_id), item_offset),
                        _ => (None, 0),
                    },
                    None => (None, 0),
                };
                return Some(CursorPlan::FilterMap {
                    source,
                    inner_item_layout,
                    opt_layout,
                    opt_item_offset,
                });
            }
            _ => {
                if let Some(plan) = adapters::link_extra_adapters(
                    member_name,
                    dst_item_layout,
                    args,
                    layouts,
                    module,
                ) {
                    return Some(plan);
                }
            }
        }
    }

    if owner_name == "Iterator"
        && let Some(plan) = adapters::link_min_max(member_name, dst, args, layouts, module)
    {
        return Some(plan);
    }

    if member_name == "next"
        && args.len() == 1
        && (VmCursor::is_cursor_type_name(owner_name) || owner_name == "Iterator")
    {
        let VmLayoutKind::VmRef {
            mutable: true,
            inner,
        } = layouts.get(args[0].layout_id).kind
        else {
            return None;
        };
        if !matches!(layouts.get(inner).kind, VmLayoutKind::VmCursor { .. }) {
            return None;
        }
        let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
            return None;
        };
        let may_be_lazy = match &layouts.get(inner).ty {
            Type::Named { name, .. } => matches!(name.as_str(), "Iter" | "core::iter::Iter"),
            _ => true,
        };
        return Some(CursorPlan::Next {
            item_layout: item,
            item_offset,
            fallback_import,
            may_be_lazy,
        });
    }

    None
}

impl VirtualMachine<'_> {
    pub(super) fn take_lazy_source(
        &self,
        base: *mut u8,
        frame_depth: u16,
        slot: SlotRef,
        plan: LazySourcePlan,
        span: Span,
    ) -> Result<VmLazySource, BytecodeError> {
        let src_ptr = unsafe { base.add(slot.byte_offset as usize) };
        match plan {
            LazySourcePlan::Cursor => {
                let cursor = unsafe { ptr::read(src_ptr.cast::<VmCursor>()) };
                if slot.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            slot.drop_bit_start,
                            slot.drop_bit_len,
                        );
                    }
                }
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
                        slot.layout_id,
                        Rc::clone(&self.linked.layout_table),
                        frame_depth,
                        span,
                    )?
                };
                if slot.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            slot.drop_bit_start,
                            slot.drop_bit_len,
                        );
                    }
                }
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
                    bridge::slot_to_value_mode(
                        src_ptr,
                        slot.layout_id,
                        SlotReadMode::Move,
                        self.linked,
                    )
                    .map_err(|msg| BytecodeError::new(msg, span))?
                };
                if slot.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            slot.drop_bit_start,
                            slot.drop_bit_len,
                        );
                    }
                }
                Ok(VmLazySource::Dynamic(val))
            }
        }
    }

    pub(super) fn take_fn_mut_callable(
        &self,
        base: *mut u8,
        slot: SlotRef,
        adapter_name: &str,
        span: Span,
    ) -> Result<VmCallable, BytecodeError> {
        let func = unsafe { ptr::read(base.add(slot.byte_offset as usize).cast::<VmCallable>()) };
        if slot.drop_bit_len > 0 {
            unsafe {
                raw_ops::bits_clear_range(
                    base.cast::<u64>(),
                    slot.drop_bit_start,
                    slot.drop_bit_len,
                );
            }
        }
        if !func.0.capability.satisfies(CallableKind::Mut) {
            return Err(BytecodeError::new(
                format!("`{adapter_name}` requires a repeatable FnMut callable, found FnOnce"),
                span,
            ));
        }
        Ok(func)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::image) fn exec_cursor_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        plan: &CursorPlan,
        args: &[SlotRef],
        direct_arg0: Option<DirectLocalBorrow>,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            CursorPlan::StrSplit | CursorPlan::StrRsplit => {
                let source =
                    unsafe { ptr::read(base.add(args[0].byte_offset as usize).cast::<VmStrRef>()) };
                if args[0].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[0].drop_bit_start,
                            args[0].drop_bit_len,
                        );
                    }
                }
                let pat_ref = unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                let pat_str = unsafe { pat_ref.as_str() };
                let (pattern, single_byte, flags) = if pat_str.len() == 1 {
                    (VmString::new(), pat_str.as_bytes()[0], SPLIT_SINGLE_BYTE)
                } else if pat_str.is_empty() {
                    (VmString::new(), 0, SPLIT_EMPTY)
                } else {
                    (VmString::from_str(pat_str), 0, 0)
                };
                self.drop_str_ref_slot(base, args[1]);
                let state = if matches!(plan, CursorPlan::StrSplit) {
                    VmCursorState::StrSplit {
                        source,
                        pattern,
                        offset: 0,
                        single_byte,
                        flags,
                    }
                } else {
                    let end = source.len;
                    VmCursorState::StrRsplit {
                        source,
                        pattern,
                        end,
                        single_byte,
                        flags,
                    }
                };
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), VmCursor::new(state));
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::StrMatchIndices {
                idx_offset,
                str_offset,
            } => {
                let source =
                    unsafe { ptr::read(base.add(args[0].byte_offset as usize).cast::<VmStrRef>()) };
                if args[0].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[0].drop_bit_start,
                            args[0].drop_bit_len,
                        );
                    }
                }
                let pat_ref = unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                let pat_str = unsafe { pat_ref.as_str() };
                let (pattern, flags) = if pat_str.is_empty() {
                    (VmString::new(), SPLIT_EMPTY)
                } else {
                    (VmString::from_str(pat_str), 0)
                };
                self.drop_str_ref_slot(base, args[1]);
                let cursor = VmCursor::new(VmCursorState::StrMatchIndices {
                    source,
                    pattern,
                    offset: 0,
                    idx_offset: *idx_offset,
                    str_offset: *str_offset,
                    flags,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::StrChars
            | CursorPlan::StrBytes
            | CursorPlan::StrLines
            | CursorPlan::StrSplitWhitespace
            | CursorPlan::StrCharIndices { .. } => {
                let source =
                    unsafe { ptr::read(base.add(args[0].byte_offset as usize).cast::<VmStrRef>()) };
                if args[0].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[0].drop_bit_start,
                            args[0].drop_bit_len,
                        );
                    }
                }
                let state = match plan {
                    CursorPlan::StrChars => VmCursorState::StrChars { source, offset: 0 },
                    CursorPlan::StrBytes => VmCursorState::StrBytes { source, offset: 0 },
                    CursorPlan::StrLines => VmCursorState::StrLines { source, offset: 0 },
                    CursorPlan::StrSplitWhitespace => {
                        VmCursorState::StrSplitWhitespace { source, offset: 0 }
                    }
                    CursorPlan::StrCharIndices {
                        idx_offset,
                        ch_offset,
                    } => VmCursorState::StrCharIndices {
                        source,
                        offset: 0,
                        idx_offset: *idx_offset,
                        ch_offset: *ch_offset,
                    },
                    _ => unreachable!(),
                };
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), VmCursor::new(state));
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Take { source } => {
                let remaining = unsafe { *base.add(args[1].byte_offset as usize).cast::<usize>() };
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::Take { remaining },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Skip {
                source,
                item_layout,
            } => {
                let remaining = unsafe { *base.add(args[1].byte_offset as usize).cast::<usize>() };
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::Skip {
                        remaining,
                        item_layout: *item_layout,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Enumerate { source } => {
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::Enumerate { index: 0 },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Map {
                source,
                inner_item_layout,
            } => {
                let func = match self.take_fn_mut_callable(base, args[1], "Iterator::map", span) {
                    Ok(func) => func,
                    Err(err) => {
                        self.exec_drop_register(base, args[0]);
                        return Err(err);
                    }
                };
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::Map {
                        func,
                        inner_item_layout: *inner_item_layout,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Filter { source, ref_layout } => {
                let func = match self.take_fn_mut_callable(base, args[1], "Iterator::filter", span)
                {
                    Ok(func) => func,
                    Err(err) => {
                        self.exec_drop_register(base, args[0]);
                        return Err(err);
                    }
                };
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::Filter {
                        func,
                        ref_layout: *ref_layout,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::FilterMap {
                source,
                inner_item_layout,
                opt_layout,
                opt_item_offset,
            } => {
                let func =
                    match self.take_fn_mut_callable(base, args[1], "Iterator::filter_map", span) {
                        Ok(func) => func,
                        Err(err) => {
                            self.exec_drop_register(base, args[0]);
                            return Err(err);
                        }
                    };
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::FilterMap {
                        func,
                        inner_item_layout: *inner_item_layout,
                        opt_layout: *opt_layout,
                        opt_item_offset: *opt_item_offset,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Next {
                item_layout,
                item_offset,
                fallback_import,
                ..
            } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let cursor = unsafe { &mut *target.cast::<VmCursor>() };
                let has_item = unsafe {
                    self.advance_cursor_into_slot(
                        cursor,
                        dst_ptr.add(*item_offset as usize),
                        *item_layout,
                        span,
                    )
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                let has_item = has_item?;
                unsafe {
                    *dst_ptr = u8::from(has_item);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            other => self.exec_extra_cursor_raw(base, frame_depth, dst, other, args, span),
        }
    }
}
