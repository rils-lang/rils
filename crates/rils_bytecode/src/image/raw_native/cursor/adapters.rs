//! Linking and zero-boxing execution for extended lazy adapters (`zip`, `chain`, `flat_map`,
//! `flatten`, `take_while`, `skip_while`, `copied`, `cloned`) and `min`/`max` consumers.

use std::{
    alloc::{Layout, alloc, dealloc},
    cmp::Ordering,
    ptr::{self, NonNull},
};

use rils_native::LayoutId;

use crate::image::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    containers::{
        VmCursor, VmCursorState, VmLazyAdapter, VmLazyKind,
        key_ops::{CloneDispatch, OrdDispatch},
        resolve_into_iter_plan, resolve_lazy_source_layout,
    },
    raw_ops,
    vm_op::SlotRef,
};

use super::{CursorPlan, callable_param0_and_return};

struct MinMaxScratch {
    inline: [u128; 4],
    heap: Option<(NonNull<u8>, Layout)>,
}

impl MinMaxScratch {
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
        let ptr = NonNull::new(raw).ok_or("min/max scratch allocation failed")?;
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

impl Drop for MinMaxScratch {
    fn drop(&mut self) {
        if let Some((ptr, layout)) = self.heap {
            unsafe { dealloc(ptr.as_ptr(), layout) };
        }
    }
}

pub(super) fn link_extra_adapters(
    member_name: &str,
    dst_item_layout: Option<LayoutId>,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
) -> Option<CursorPlan> {
    match member_name {
        "zip" if args.len() == 2 => {
            let dst_tuple = dst_item_layout?;
            let VmLayoutKind::Tuple { fields, .. } = &layouts.get(dst_tuple).kind else {
                return None;
            };
            if fields.len() != 2 {
                return None;
            }
            let (source, _) = resolve_lazy_source_layout(args[0].layout_id, layouts, module);
            let (second, _) = resolve_into_iter_plan(args[1].layout_id, layouts, module);
            Some(CursorPlan::Zip {
                source,
                second,
                left_offset: fields[0].offset,
                right_offset: fields[1].offset,
                left_layout: fields[0].layout_id,
                right_layout: fields[1].layout_id,
            })
        }
        "chain" if args.len() == 2 => {
            let (source, _) = resolve_lazy_source_layout(args[0].layout_id, layouts, module);
            let (second, _) = resolve_into_iter_plan(args[1].layout_id, layouts, module);
            Some(CursorPlan::Chain { source, second })
        }
        "flat_map" if args.len() == 2 => {
            let (param0, ret) = callable_param0_and_return(args[1], layouts)?;
            let (source, src_item) = resolve_lazy_source_layout(args[0].layout_id, layouts, module);
            let inner_item_layout = src_item.or(param0)?;
            let iterable_layout = ret?;
            let (into_iter, _) = resolve_into_iter_plan(iterable_layout, layouts, module);
            Some(CursorPlan::FlatMap {
                source,
                inner_item_layout,
                iterable_layout,
                into_iter,
            })
        }
        "flatten" if args.len() == 1 => {
            let (source, src_item) = resolve_lazy_source_layout(args[0].layout_id, layouts, module);
            let iterable_layout = src_item?;
            let (into_iter, _) = resolve_into_iter_plan(iterable_layout, layouts, module);
            Some(CursorPlan::Flatten {
                source,
                iterable_layout,
                into_iter,
            })
        }
        "take_while" if args.len() == 2 => {
            let (param0, _) = callable_param0_and_return(args[1], layouts)?;
            let (source, _) = resolve_lazy_source_layout(args[0].layout_id, layouts, module);
            Some(CursorPlan::TakeWhile {
                source,
                ref_layout: param0,
            })
        }
        "skip_while" if args.len() == 2 => {
            let (param0, _) = callable_param0_and_return(args[1], layouts)?;
            let (source, _) = resolve_lazy_source_layout(args[0].layout_id, layouts, module);
            Some(CursorPlan::SkipWhile {
                source,
                ref_layout: param0,
            })
        }
        "copied" if args.len() == 1 => {
            let (source, src_item) = resolve_lazy_source_layout(args[0].layout_id, layouts, module);
            let ref_layout = src_item?;
            let VmLayoutKind::VmRef { mutable: false, .. } = layouts.get(ref_layout).kind else {
                return None;
            };
            Some(CursorPlan::Copied { source, ref_layout })
        }
        "cloned" if args.len() == 1 => {
            let (source, src_item) = resolve_lazy_source_layout(args[0].layout_id, layouts, module);
            let ref_layout = src_item?;
            let VmLayoutKind::VmRef {
                mutable: false,
                inner,
            } = layouts.get(ref_layout).kind
            else {
                return None;
            };
            let clone = Box::new(CloneDispatch::resolve(inner, layouts, module));
            Some(CursorPlan::Cloned {
                source,
                ref_layout,
                clone,
            })
        }
        _ => None,
    }
}

pub(super) fn link_min_max(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
) -> Option<CursorPlan> {
    let is_max = match member_name {
        "min" => false,
        "max" => true,
        _ => return None,
    };
    if args.len() != 1 {
        return None;
    }
    let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
        return None;
    };
    let (source, _) = resolve_lazy_source_layout(args[0].layout_id, layouts, module);
    let ord = Box::new(OrdDispatch::resolve(item, layouts, module));
    Some(CursorPlan::MinMax {
        is_max,
        source,
        item_layout: item,
        opt_item_offset: item_offset,
        ord,
    })
}

impl VirtualMachine<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_extra_cursor_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        plan: &CursorPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            CursorPlan::Zip {
                source,
                second,
                left_offset,
                right_offset,
                left_layout,
                right_layout,
            } => {
                let first_source =
                    match self.take_lazy_source(base, frame_depth, args[0], *source, span) {
                        Ok(s) => s,
                        Err(err) => {
                            self.exec_drop_register(base, args[1]);
                            return Err(err);
                        }
                    };
                let second_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                if args[1].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[1].drop_bit_start,
                            args[1].drop_bit_len,
                        );
                    }
                }
                let second_source = unsafe {
                    self.convert_raw_into_lazy_source(
                        second_ptr,
                        args[1].layout_id,
                        frame_depth,
                        *second,
                        span,
                    )?
                };
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source: first_source,
                    kind: VmLazyKind::Zip {
                        second: Box::new(second_source),
                        left_offset: *left_offset,
                        right_offset: *right_offset,
                        left_layout: *left_layout,
                        right_layout: *right_layout,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Chain { source, second } => {
                let first_source =
                    match self.take_lazy_source(base, frame_depth, args[0], *source, span) {
                        Ok(s) => s,
                        Err(err) => {
                            self.exec_drop_register(base, args[1]);
                            return Err(err);
                        }
                    };
                let second_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                if args[1].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[1].drop_bit_start,
                            args[1].drop_bit_len,
                        );
                    }
                }
                let second_source = unsafe {
                    self.convert_raw_into_lazy_source(
                        second_ptr,
                        args[1].layout_id,
                        frame_depth,
                        *second,
                        span,
                    )?
                };
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source: first_source,
                    kind: VmLazyKind::Chain {
                        first_done: false,
                        second: Box::new(second_source),
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::FlatMap {
                source,
                inner_item_layout,
                iterable_layout,
                into_iter,
            } => {
                let func =
                    match self.take_fn_mut_callable(base, args[1], "Iterator::flat_map", span) {
                        Ok(func) => func,
                        Err(err) => {
                            self.exec_drop_register(base, args[0]);
                            return Err(err);
                        }
                    };
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::FlatMap {
                        func,
                        inner_item_layout: *inner_item_layout,
                        iterable_layout: *iterable_layout,
                        into_iter: *into_iter,
                        current_inner: None,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Flatten {
                source,
                iterable_layout,
                into_iter,
            } => {
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::Flatten {
                        iterable_layout: *iterable_layout,
                        into_iter: *into_iter,
                        current_inner: None,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::TakeWhile { source, ref_layout } => {
                let func =
                    match self.take_fn_mut_callable(base, args[1], "Iterator::take_while", span) {
                        Ok(func) => func,
                        Err(err) => {
                            self.exec_drop_register(base, args[0]);
                            return Err(err);
                        }
                    };
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::TakeWhile {
                        func,
                        ref_layout: *ref_layout,
                        done: false,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::SkipWhile { source, ref_layout } => {
                let func =
                    match self.take_fn_mut_callable(base, args[1], "Iterator::skip_while", span) {
                        Ok(func) => func,
                        Err(err) => {
                            self.exec_drop_register(base, args[0]);
                            return Err(err);
                        }
                    };
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::SkipWhile {
                        func,
                        ref_layout: *ref_layout,
                        skipping: true,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Copied { source, ref_layout } => {
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::Copied {
                        ref_layout: *ref_layout,
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Cloned {
                source,
                ref_layout,
                clone,
            } => {
                let source = self.take_lazy_source(base, frame_depth, args[0], *source, span)?;
                let cursor = VmCursor::new(VmCursorState::Lazy(Box::new(VmLazyAdapter {
                    source,
                    kind: VmLazyKind::Cloned {
                        ref_layout: *ref_layout,
                        clone: clone.clone(),
                    },
                })));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::MinMax {
                is_max,
                source,
                item_layout,
                opt_item_offset,
                ord,
            } => self.exec_min_max_raw(
                base,
                frame_depth,
                dst,
                *is_max,
                *source,
                *item_layout,
                *opt_item_offset,
                ord,
                args[0],
                span,
            ),
            _ => unreachable!("core cursor plans handled in exec_cursor_raw"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn exec_min_max_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        is_max: bool,
        source_plan: super::LazySourcePlan,
        item_layout: LayoutId,
        opt_item_offset: u32,
        ord: &OrdDispatch,
        arg0: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let mut source = self.take_lazy_source(base, frame_depth, arg0, source_plan, span)?;
        let item_vm_layout = self.layouts().get(item_layout);
        let item_size = item_vm_layout.size as usize;
        let item_align = usize::from(item_vm_layout.align);
        let mut best_scratch = MinMaxScratch::new(item_size, item_align)
            .map_err(|msg| BytecodeError::new(msg, span))?;
        let mut cand_scratch = MinMaxScratch::new(item_size, item_align)
            .map_err(|msg| BytecodeError::new(msg, span))?;
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };

        let has_first = unsafe {
            self.advance_lazy_source(&mut source, best_scratch.as_mut_ptr(), item_layout, span)?
        };
        if !has_first {
            unsafe {
                *dst_ptr = 0u8;
                self.mark_slot_init(base, dst);
            }
            return Ok(());
        }

        let ord = ord.clone();
        loop {
            let next_steps = self.state.steps + 1;
            if next_steps > self.state.max_steps {
                unsafe {
                    raw_ops::drop_fully_initialized(
                        best_scratch.as_mut_ptr(),
                        item_layout,
                        self.layouts(),
                    );
                }
                return Err(BytecodeError::new(
                    format!(
                        "bytecode execution exceeded the {} step limit",
                        self.state.max_steps
                    ),
                    span,
                ));
            }
            self.state.steps = next_steps;

            let has_next = match unsafe {
                self.advance_lazy_source(&mut source, cand_scratch.as_mut_ptr(), item_layout, span)
            } {
                Ok(has) => has,
                Err(err) => {
                    unsafe {
                        raw_ops::drop_fully_initialized(
                            best_scratch.as_mut_ptr(),
                            item_layout,
                            self.layouts(),
                        );
                    }
                    return Err(err);
                }
            };
            if !has_next {
                break;
            }
            let ordering = match unsafe {
                ord.cmp_vm(
                    self,
                    cand_scratch.as_mut_ptr() as *const u8,
                    best_scratch.as_mut_ptr() as *const u8,
                    span,
                )
            } {
                Ok(ordering) => ordering,
                Err(err) => {
                    unsafe {
                        raw_ops::drop_fully_initialized(
                            cand_scratch.as_mut_ptr(),
                            item_layout,
                            self.layouts(),
                        );
                        raw_ops::drop_fully_initialized(
                            best_scratch.as_mut_ptr(),
                            item_layout,
                            self.layouts(),
                        );
                    }
                    return Err(err);
                }
            };
            let replace = if is_max {
                ordering != Ordering::Less
            } else {
                ordering == Ordering::Less
            };
            if replace {
                unsafe {
                    raw_ops::drop_fully_initialized(
                        best_scratch.as_mut_ptr(),
                        item_layout,
                        self.layouts(),
                    );
                    if item_size > 0 {
                        ptr::copy_nonoverlapping(
                            cand_scratch.as_mut_ptr(),
                            best_scratch.as_mut_ptr(),
                            item_size,
                        );
                    }
                }
            } else {
                unsafe {
                    raw_ops::drop_fully_initialized(
                        cand_scratch.as_mut_ptr(),
                        item_layout,
                        self.layouts(),
                    );
                }
            }
        }

        unsafe {
            *dst_ptr = 1u8;
            if item_size > 0 {
                ptr::copy_nonoverlapping(
                    best_scratch.as_mut_ptr(),
                    dst_ptr.add(opt_item_offset as usize),
                    item_size,
                );
            }
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }
}
