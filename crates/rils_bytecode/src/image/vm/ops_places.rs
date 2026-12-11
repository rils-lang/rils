//! Direct linear-frame execution of place projection `VmOp`s (`TakePlace`, `StorePlace`, `BorrowPlace`).

use std::{
    ptr::{self, NonNull},
    rc::Rc,
};

use rils_execution::value::{
    ReferenceValue, Value, dynamic_sequence, record_codec::NativeRecordCodec,
};
use rils_native::LayoutId;

use super::*;
use crate::image::{
    FramePlan, VmLayoutKind,
    borrow::{
        BorrowHeader, DynamicRefGuard, HeapTempGuard, ModuleSlot, ModuleSlotOrigin, VmRef,
        VmRefKind, VmSliceRef,
    },
    bridge::{self, SlotReadMode},
    containers::{ContainerBorrowLease, RawCollectionData, VmCollection, VmCollectionKind},
    raw_ops,
    vm_op::{CompiledPlace, CompiledPlaceStep, SlotRef},
};

pub(super) enum PlaceCursor {
    Direct {
        ptr: *mut u8,
        layout_id: LayoutId,
        flags: Option<(*mut u64, u16)>,
        header: Option<*const BorrowHeader>,
        mutable: bool,
        depth: u16,
        through_ref: bool,
        via_index: bool,
        origin: ModuleSlotOrigin,
        /// `Some` when walking directly through a `HeapTempGuard` (keeps guard alive).
        heap_guard: Option<Rc<HeapTempGuard>>,
        /// `Some` when walking directly through a raw VM collection (`&v[i]` / `&v[i].field`).
        container_lease: Option<Rc<ContainerBorrowLease>>,
        _keep_module: Option<Rc<ModuleSlot>>,
    },
    Dynamic {
        reference: Rc<ReferenceValue>,
        root_depth: u16,
        root_header: Option<*const BorrowHeader>,
        mutable: bool,
        via_index: bool,
    },
}

impl VirtualMachine<'_> {
    fn walk_place(
        &mut self,
        base: *mut u8,
        plan: &FramePlan,
        place: &CompiledPlace,
        acquire_lease: bool,
        span: Span,
    ) -> Result<PlaceCursor, BytecodeError> {
        let resolved = self.resolve_local(base, plan, place.local as usize, span)?;
        if let Some(cell) = resolved.init_cell
            && !unsafe { (*cell).get() }
        {
            return Err(BytecodeError::new(
                "use of moved or uninitialized local",
                span,
            ));
        }
        let layouts = self.layouts();
        let root_drop_bits = layouts.get(resolved.layout_id).drop_bits;
        let mut cursor = PlaceCursor::Direct {
            ptr: resolved.ptr,
            layout_id: resolved.layout_id,
            flags: (root_drop_bits > 0).then_some((resolved.flags, resolved.bit_start)),
            header: resolved.header,
            mutable: resolved.mutable,
            depth: resolved.depth,
            through_ref: false,
            via_index: false,
            origin: resolved.origin,
            heap_guard: None,
            container_lease: None,
            _keep_module: resolved._keep_module,
        };

        for step in &place.steps {
            cursor = self.advance_place_step(base, cursor, step, acquire_lease, span)?;
        }
        Ok(cursor)
    }

    fn advance_place_step(
        &mut self,
        base: *mut u8,
        cursor: PlaceCursor,
        step: &CompiledPlaceStep,
        acquire_lease: bool,
        span: Span,
    ) -> Result<PlaceCursor, BytecodeError> {
        if let CompiledPlaceStep::MapIndex {
            index_off,
            index_layout,
            key_offset,
            val_offset,
            val_layout,
            str_ref_key,
            kind,
        } = step
        {
            return self.advance_map_index_step(
                base,
                cursor,
                *index_off,
                *index_layout,
                *key_offset,
                *val_offset,
                *val_layout,
                *str_ref_key,
                kind,
                acquire_lease,
                span,
            );
        }
        let layouts = self.layouts();
        match (cursor, step) {
            (
                PlaceCursor::Direct {
                    ptr,
                    flags,
                    mutable: outer_mutable,
                    through_ref: outer_through_ref,
                    ..
                },
                CompiledPlaceStep::DerefRef { inner_layout },
            ) => {
                if let Some((f, bs)) = flags
                    && !unsafe { raw_ops::bit_get(f, bs) }
                {
                    return Err(BytecodeError::new(
                        "use of moved or uninitialized local",
                        span,
                    ));
                }
                let vm_ref = unsafe { ptr::read(ptr.cast::<VmRef>()) };
                let eff_mut = if outer_through_ref {
                    outer_mutable && vm_ref.is_mutable()
                } else {
                    vm_ref.is_mutable()
                };
                match vm_ref.kind() {
                    VmRefKind::Static => Ok(PlaceCursor::Direct {
                        ptr: vm_ref.target.as_ptr(),
                        layout_id: *inner_layout,
                        flags: None,
                        header: None,
                        mutable: false,
                        depth: BorrowHeader::STATIC_DEPTH,
                        through_ref: true,
                        via_index: false,
                        origin: ModuleSlotOrigin::Local,
                        heap_guard: None,
                        container_lease: None,
                        _keep_module: None,
                    }),
                    VmRefKind::Stack(header) => Ok(PlaceCursor::Direct {
                        ptr: vm_ref.target.as_ptr(),
                        layout_id: *inner_layout,
                        flags: None,
                        header: Some(header),
                        mutable: eff_mut,
                        depth: unsafe { (*header).frame_depth() },
                        through_ref: true,
                        via_index: false,
                        origin: ModuleSlotOrigin::Local,
                        heap_guard: None,
                        container_lease: None,
                        _keep_module: None,
                    }),
                    VmRefKind::HeapTemp(guard_ptr) => {
                        let guard = unsafe {
                            Rc::increment_strong_count(guard_ptr);
                            Rc::from_raw(guard_ptr)
                        };
                        let depth = guard.frame_depth;
                        let header = Some(guard.headers.as_ptr());
                        Ok(PlaceCursor::Direct {
                            ptr: vm_ref.target.as_ptr(),
                            layout_id: *inner_layout,
                            flags: None,
                            header,
                            mutable: eff_mut,
                            depth,
                            through_ref: true,
                            via_index: false,
                            origin: ModuleSlotOrigin::Local,
                            heap_guard: Some(guard),
                            container_lease: None,
                            _keep_module: None,
                        })
                    }
                    VmRefKind::Container(lease_ptr) => {
                        let lease = unsafe {
                            Rc::increment_strong_count(lease_ptr);
                            Rc::from_raw(lease_ptr)
                        };
                        let depth = lease.root_depth;
                        Ok(PlaceCursor::Direct {
                            ptr: vm_ref.target.as_ptr(),
                            layout_id: *inner_layout,
                            flags: None,
                            header: None,
                            mutable: eff_mut,
                            depth,
                            through_ref: true,
                            via_index: false,
                            origin: ModuleSlotOrigin::Local,
                            heap_guard: None,
                            container_lease: Some(lease),
                            _keep_module: None,
                        })
                    }
                    VmRefKind::Dynamic(guard_ptr) => {
                        let guard = unsafe { &*guard_ptr };
                        let eff_mut = eff_mut && guard.reference.mutable;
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
                        Ok(PlaceCursor::Dynamic {
                            reference,
                            root_depth: guard.root_depth,
                            root_header: guard.root_header,
                            mutable: eff_mut,
                            via_index: false,
                        })
                    }
                }
            }
            (
                PlaceCursor::Dynamic {
                    reference,
                    root_depth,
                    root_header,
                    mutable,
                    ..
                },
                CompiledPlaceStep::DerefRef { .. },
            ) => {
                let nested = reference
                    .projection_next()
                    .map_err(|msg| BytecodeError::new(msg, span))?
                    .ok_or_else(|| {
                        BytecodeError::new("cannot dereference a non-reference value", span)
                    })?;
                let eff_mut = mutable && nested.mutable;
                Ok(PlaceCursor::Dynamic {
                    reference: nested,
                    root_depth,
                    root_header,
                    mutable: eff_mut,
                    via_index: false,
                })
            }
            (
                PlaceCursor::Direct {
                    ptr,
                    flags,
                    header,
                    mutable,
                    depth,
                    through_ref,
                    via_index,
                    origin,
                    heap_guard,
                    container_lease,
                    _keep_module,
                    ..
                },
                CompiledPlaceStep::Field {
                    offset,
                    layout_id,
                    drop_bit_offset,
                    borrow_node_delta,
                    parent_has_header_bit,
                    ..
                },
            ) => {
                if let Some((f, bs)) = flags
                    && *parent_has_header_bit
                    && !unsafe { raw_ops::bit_get(f, bs) }
                {
                    return Err(BytecodeError::new(
                        "use of moved or uninitialized local",
                        span,
                    ));
                }
                let next_ptr = unsafe { ptr.add(*offset as usize) };
                let field_drop_bits = layouts.get(*layout_id).drop_bits;
                let next_flags = if via_index {
                    // Array elements only track 1 whole-element drop bit, never per-field bits.
                    None
                } else {
                    flags.and_then(|(f, bs)| {
                        (field_drop_bits > 0).then_some((f, bs + *drop_bit_offset))
                    })
                };
                let next_header = if heap_guard.is_some() {
                    header
                } else {
                    header.map(|h| {
                        if unsafe { (*h).is_coarse_leaf() } {
                            h
                        } else {
                            unsafe { h.add(*borrow_node_delta as usize) }
                        }
                    })
                };
                Ok(PlaceCursor::Direct {
                    ptr: next_ptr,
                    layout_id: *layout_id,
                    flags: next_flags,
                    header: next_header,
                    mutable,
                    depth,
                    through_ref,
                    via_index,
                    origin,
                    heap_guard,
                    container_lease,
                    _keep_module,
                })
            }
            (
                PlaceCursor::Dynamic {
                    reference,
                    root_depth,
                    root_header,
                    mutable,
                    via_index,
                    ..
                },
                CompiledPlaceStep::Field { field_index, .. },
            ) => {
                let projected = reference
                    .project_native_field_with(|_| Ok(Some(*field_index as usize)))
                    .map_err(|msg| BytecodeError::new(msg, span))?
                    .ok_or_else(|| {
                        BytecodeError::new(
                            "place projection does not match its native reference",
                            span,
                        )
                    })?;
                Ok(PlaceCursor::Dynamic {
                    reference: Rc::new(projected),
                    root_depth,
                    root_header,
                    mutable: mutable && reference.mutable,
                    via_index,
                })
            }
            (
                PlaceCursor::Direct {
                    ptr,
                    flags,
                    header,
                    mutable,
                    depth,
                    through_ref,
                    origin,
                    heap_guard,
                    container_lease,
                    _keep_module,
                    ..
                },
                CompiledPlaceStep::ArrayIndex {
                    index_off,
                    item_layout,
                    length,
                    stride,
                    per_elem_drop,
                    elem_borrow_nodes,
                    per_elem_borrow,
                },
            ) => {
                let index = unsafe { ptr::read(base.add(*index_off as usize).cast::<usize>()) };
                if index >= *length {
                    return Err(BytecodeError::new(
                        format!("index {index} is out of bounds"),
                        span,
                    ));
                }
                if let Some((f, bs)) = flags {
                    let bit = if *per_elem_drop {
                        bs + index as u16
                    } else {
                        bs
                    };
                    if !unsafe { raw_ops::bit_get(f, bit) } {
                        return Err(BytecodeError::new(
                            "use of moved or uninitialized local",
                            span,
                        ));
                    }
                }
                let next_ptr = unsafe { ptr.add(index * (*stride as usize)) };
                let next_flags = flags.map(|(f, bs)| {
                    if *per_elem_drop {
                        (f, bs + index as u16)
                    } else {
                        (f, bs)
                    }
                });
                let next_header = if heap_guard.is_some() || !*per_elem_borrow {
                    header
                } else {
                    header.map(|h| {
                        if unsafe { (*h).is_coarse_leaf() } {
                            h
                        } else {
                            unsafe { h.add(1 + index * usize::from(*elem_borrow_nodes)) }
                        }
                    })
                };
                Ok(PlaceCursor::Direct {
                    ptr: next_ptr,
                    layout_id: *item_layout,
                    flags: next_flags,
                    header: next_header,
                    mutable,
                    depth,
                    through_ref,
                    via_index: true,
                    origin,
                    heap_guard,
                    container_lease,
                    _keep_module,
                })
            }
            (
                PlaceCursor::Direct {
                    ptr,
                    flags,
                    mutable: outer_mutable,
                    through_ref: outer_through_ref,
                    ..
                },
                CompiledPlaceStep::SliceIndex {
                    index_off,
                    item_layout,
                    stride,
                },
            ) => {
                if let Some((f, bs)) = flags
                    && !unsafe { raw_ops::bit_get(f, bs) }
                {
                    return Err(BytecodeError::new(
                        "use of moved or uninitialized local",
                        span,
                    ));
                }
                let slice_ref = unsafe { ptr::read(ptr.cast::<VmSliceRef>()) };
                let index = unsafe { ptr::read(base.add(*index_off as usize).cast::<usize>()) };
                if index >= slice_ref.len {
                    return Err(BytecodeError::new(
                        format!("sequence index {index} is out of bounds"),
                        span,
                    ));
                }
                let eff_mut = if outer_through_ref {
                    outer_mutable && slice_ref.is_mutable()
                } else {
                    slice_ref.is_mutable()
                };
                match slice_ref.guard_kind() {
                    VmRefKind::Static => Ok(PlaceCursor::Direct {
                        ptr: unsafe { slice_ref.ptr.as_ptr().add(index * (*stride as usize)) },
                        layout_id: *item_layout,
                        flags: None,
                        header: None,
                        mutable: false,
                        depth: BorrowHeader::STATIC_DEPTH,
                        through_ref: true,
                        via_index: true,
                        origin: ModuleSlotOrigin::Local,
                        heap_guard: None,
                        container_lease: None,
                        _keep_module: None,
                    }),
                    VmRefKind::Stack(header) => Ok(PlaceCursor::Direct {
                        ptr: unsafe { slice_ref.ptr.as_ptr().add(index * (*stride as usize)) },
                        layout_id: *item_layout,
                        flags: None,
                        header: Some(header),
                        mutable: eff_mut,
                        depth: unsafe { (*header).frame_depth() },
                        through_ref: true,
                        via_index: true,
                        origin: ModuleSlotOrigin::Local,
                        heap_guard: None,
                        container_lease: None,
                        _keep_module: None,
                    }),
                    VmRefKind::HeapTemp(guard_ptr) => {
                        let guard = unsafe {
                            Rc::increment_strong_count(guard_ptr);
                            Rc::from_raw(guard_ptr)
                        };
                        let depth = guard.frame_depth;
                        let header = Some(guard.headers.as_ptr());
                        Ok(PlaceCursor::Direct {
                            ptr: unsafe { slice_ref.ptr.as_ptr().add(index * (*stride as usize)) },
                            layout_id: *item_layout,
                            flags: None,
                            header,
                            mutable: eff_mut,
                            depth,
                            through_ref: true,
                            via_index: true,
                            origin: ModuleSlotOrigin::Local,
                            heap_guard: Some(guard),
                            container_lease: None,
                            _keep_module: None,
                        })
                    }
                    VmRefKind::Container(lease_ptr) => {
                        let lease = unsafe {
                            Rc::increment_strong_count(lease_ptr);
                            Rc::from_raw(lease_ptr)
                        };
                        let depth = lease.root_depth;
                        Ok(PlaceCursor::Direct {
                            ptr: unsafe { slice_ref.ptr.as_ptr().add(index * (*stride as usize)) },
                            layout_id: *item_layout,
                            flags: None,
                            header: None,
                            mutable: eff_mut,
                            depth,
                            through_ref: true,
                            via_index: true,
                            origin: ModuleSlotOrigin::Local,
                            heap_guard: None,
                            container_lease: Some(lease),
                            _keep_module: None,
                        })
                    }
                    VmRefKind::Dynamic(guard_ptr) => {
                        let guard = unsafe { &*guard_ptr };
                        let projected = guard
                            .reference
                            .project_native_index(index)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                            .ok_or_else(|| {
                                BytecodeError::new(
                                    "place projection does not match its native reference",
                                    span,
                                )
                            })?;
                        Ok(PlaceCursor::Dynamic {
                            reference: Rc::new(projected),
                            root_depth: guard.root_depth,
                            root_header: guard.root_header,
                            mutable: eff_mut && guard.reference.mutable,
                            via_index: true,
                        })
                    }
                }
            }
            (
                PlaceCursor::Dynamic {
                    reference,
                    root_depth,
                    root_header,
                    mutable,
                    ..
                },
                CompiledPlaceStep::ArrayIndex { index_off, .. }
                | CompiledPlaceStep::SliceIndex { index_off, .. }
                | CompiledPlaceStep::DynamicIndex { index_off, .. },
            ) => {
                let index = unsafe { ptr::read(base.add(*index_off as usize).cast::<usize>()) };
                let projected = reference
                    .project_native_index(index)
                    .map_err(|msg| BytecodeError::new(msg, span))?
                    .ok_or_else(|| {
                        BytecodeError::new(
                            "place projection does not match its native reference",
                            span,
                        )
                    })?;
                Ok(PlaceCursor::Dynamic {
                    reference: Rc::new(projected),
                    root_depth,
                    root_header,
                    mutable: mutable && reference.mutable,
                    via_index: true,
                })
            }
            (
                PlaceCursor::Direct {
                    ptr,
                    layout_id,
                    flags,
                    header,
                    mutable,
                    depth,
                    heap_guard,
                    container_lease,
                    ..
                },
                CompiledPlaceStep::DynamicIndex { index_off, .. },
            ) => {
                // `HeapTempGuard` owns `header`; do not hand a raw pointer into its
                // heap-allocated headers to a lease/dynamic cursor that drops `heap_guard`.
                let root_header = if heap_guard.is_some() { None } else { header };
                if let Some((f, bs)) = flags
                    && !unsafe { raw_ops::bit_get(f, bs) }
                {
                    return Err(BytecodeError::new(
                        "use of moved or uninitialized local",
                        span,
                    ));
                }
                let index = unsafe { ptr::read(base.add(*index_off as usize).cast::<usize>()) };
                if let VmLayoutKind::VmCollection {
                    kind: VmCollectionKind::Vec,
                    entry_layout: Some(elem_layout),
                    ..
                } = layouts.get(layout_id).kind
                {
                    let col = unsafe { &*ptr.cast::<VmCollection>() };
                    let cell = col.cell();
                    let elem_ptr = {
                        let RawCollectionData::Vec(buf) = (unsafe { &*cell.data.get() }) else {
                            unreachable!()
                        };
                        if index >= buf.len() {
                            return Err(BytecodeError::new(
                                format!("sequence index {index} is out of bounds"),
                                span,
                            ));
                        }
                        unsafe { buf.elem_ptr(index) }
                    };
                    let lease = if acquire_lease {
                        Some(
                            unsafe {
                                ContainerBorrowLease::new_nested(
                                    Rc::clone(cell),
                                    false,
                                    depth,
                                    root_header,
                                    container_lease,
                                )
                            }
                            .map_err(|msg| BytecodeError::new(msg, span))?,
                        )
                    } else {
                        None
                    };
                    return Ok(PlaceCursor::Direct {
                        ptr: elem_ptr,
                        layout_id: elem_layout,
                        flags: None,
                        header: None,
                        mutable,
                        depth,
                        through_ref: true,
                        via_index: true,
                        origin: ModuleSlotOrigin::Local,
                        heap_guard: None,
                        container_lease: lease,
                        _keep_module: None,
                    });
                }
                let value = unsafe { &mut *ptr.cast::<Value>() };
                if let Value::Dynamic(object) = value
                    && object.is_inline()
                {
                    let Value::Dynamic(object) =
                        std::mem::replace(value, Value::from(crate::value::native_unit()))
                    else {
                        unreachable!()
                    };
                    *value = Value::Dynamic(object.into_shared());
                }
                let Value::Dynamic(object) = value else {
                    return Err(BytecodeError::new(
                        format!("cannot index into {}", value.type_name()),
                        span,
                    ));
                };
                let codec = Rc::new(NativeRecordCodec::with_definitions(
                    &self.linked.native_context.structs,
                    &self.linked.native_context.enums,
                ));
                let reference = ReferenceValue::new_guarded_dynamic_indexed_element_with_codec(
                    object.clone(),
                    index,
                    mutable,
                    None,
                    Some(codec),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                Ok(PlaceCursor::Dynamic {
                    reference: Rc::new(reference),
                    root_depth: depth,
                    root_header,
                    mutable,
                    via_index: true,
                })
            }
            (
                PlaceCursor::Direct {
                    ptr,
                    flags,
                    header,
                    mutable,
                    depth,
                    heap_guard,
                    ..
                },
                CompiledPlaceStep::DynamicField { name, .. },
            ) => {
                let root_header = if heap_guard.is_some() { None } else { header };
                if let Some((f, bs)) = flags
                    && !unsafe { raw_ops::bit_get(f, bs) }
                {
                    return Err(BytecodeError::new(
                        "use of moved or uninitialized local",
                        span,
                    ));
                }
                let value = unsafe { &mut *ptr.cast::<Value>() };
                if let Value::Dynamic(object) = value
                    && object.is_inline()
                {
                    let Value::Dynamic(object) =
                        std::mem::replace(value, Value::from(crate::value::native_unit()))
                    else {
                        unreachable!()
                    };
                    *value = Value::Dynamic(object.into_shared());
                }
                let Value::Dynamic(object) = value else {
                    return Err(BytecodeError::new(
                        format!("cannot project field `{name}` on {}", value.type_name()),
                        span,
                    ));
                };
                let field_idx = object
                    .descriptor()
                    .layout()
                    .record_field_index(name)
                    .ok_or_else(|| BytecodeError::new(format!("unknown field `{name}`"), span))?;
                let reference = ReferenceValue::new_dynamic_field(
                    object.clone(),
                    field_idx,
                    mutable,
                    None,
                    self.linked.native_context.structs.clone(),
                    self.linked.native_context.enums.clone(),
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                Ok(PlaceCursor::Dynamic {
                    reference: Rc::new(reference),
                    root_depth: depth,
                    root_header,
                    mutable,
                    via_index: false,
                })
            }
            (
                PlaceCursor::Dynamic {
                    reference,
                    root_depth,
                    root_header,
                    mutable,
                    via_index,
                    ..
                },
                CompiledPlaceStep::DynamicField { name, .. },
            ) => {
                let projected = reference
                    .project_native_field(name)
                    .map_err(|msg| BytecodeError::new(msg, span))?
                    .ok_or_else(|| BytecodeError::new(format!("unknown field `{name}`"), span))?;
                Ok(PlaceCursor::Dynamic {
                    reference: Rc::new(projected),
                    root_depth,
                    root_header,
                    mutable: mutable && reference.mutable,
                    via_index,
                })
            }
            (_, CompiledPlaceStep::MapIndex { .. }) => {
                unreachable!("MapIndex handled before cursor match")
            }
        }
    }

    pub(super) fn exec_take_place(
        &mut self,
        base: *mut u8,
        plan: &FramePlan,
        dst: SlotRef,
        place: &CompiledPlace,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };

        // Fast path: single DynamicIndex step directly on a `Vec<T>` local without wrapping ReferenceValue.
        if place.steps.len() == 1
            && let CompiledPlaceStep::DynamicIndex { index_off, .. } = place.steps[0]
        {
            let layouts = self.layouts();
            let resolved = self.resolve_local(base, plan, place.local as usize, span)?;
            self.check_local_initialized(&resolved, span)?;
            match layouts.get(resolved.layout_id).kind {
                VmLayoutKind::VmCollection {
                    kind: VmCollectionKind::Vec,
                    entry_layout: Some(elem_layout),
                    ..
                } if elem_layout == dst.layout_id && layouts.get(elem_layout).is_bitwise_copy() => {
                    let index = unsafe { ptr::read(base.add(index_off as usize).cast::<usize>()) };
                    let col = unsafe { &*resolved.ptr.cast::<VmCollection>() };
                    let RawCollectionData::Vec(buf) = (unsafe { &*col.cell().data.get() }) else {
                        unreachable!()
                    };
                    if index >= buf.len() {
                        return Err(BytecodeError::new(
                            format!("sequence index {index} is out of bounds"),
                            span,
                        ));
                    }
                    if buf.elem_size > 0 {
                        unsafe {
                            ptr::copy_nonoverlapping(buf.elem_ptr(index), dst_ptr, buf.elem_size);
                        }
                    }
                    return Ok(());
                }
                VmLayoutKind::Sequence { .. } => {
                    let index = unsafe { ptr::read(base.add(index_off as usize).cast::<usize>()) };
                    let value = unsafe { &*resolved.ptr.cast::<Value>() };
                    if let Value::Dynamic(object) = value {
                        let elem = dynamic_sequence::copy_item(object, index)
                            .map_err(|msg| BytecodeError::new(msg, span))?;
                        unsafe {
                            bridge::value_to_slot_with_depth(
                                elem,
                                dst_ptr,
                                dst.layout_id,
                                self.linked,
                                resolved.depth,
                            )
                            .map_err(|msg| BytecodeError::new(msg, span))?;
                            self.mark_slot_init(base, dst);
                        }
                        return Ok(());
                    }
                }
                _ => {}
            }
        }

        let cursor = self.walk_place(base, plan, place, false, span)?;
        let layouts = self.layouts();
        match cursor {
            PlaceCursor::Direct {
                ptr,
                layout_id,
                flags,
                header,
                mutable,
                through_ref,
                via_index,
                origin,
                ..
            } => {
                let layout = layouts.get(layout_id);
                if let Some((f, bs)) = flags
                    && layout.drop_bits > 0
                    && !via_index
                    && !unsafe { raw_ops::bits_all_set(f, bs, layout.drop_bits) }
                {
                    let msg = if unsafe { raw_ops::bits_any_set(f, bs, layout.drop_bits) } {
                        "use of partially moved local"
                    } else {
                        "use of moved or uninitialized local"
                    };
                    return Err(BytecodeError::new(msg, span));
                }
                if origin == ModuleSlotOrigin::Constant {
                    unsafe {
                        raw_ops::clone_constant_in_place(ptr, dst_ptr, dst.layout_id, layouts)
                            .map_err(|msg| BytecodeError::new(msg, span))?;
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                }
                if unsafe { raw_ops::is_runtime_copy(ptr, layout_id, layouts) } {
                    if through_ref
                        && !mutable
                        && unsafe { raw_ops::contains_mutable_ref(ptr, layout_id, layouts) }
                    {
                        return Err(BytecodeError::new(
                            "cannot extract a mutable reference through a shared reference",
                            span,
                        ));
                    }
                    unsafe {
                        raw_ops::copy_in_place(ptr, dst_ptr, dst.layout_id, layouts)
                            .map_err(|msg| BytecodeError::new(msg, span))?;
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                }
                if through_ref {
                    return Err(BytecodeError::new(
                        "cannot move a non-Copy field through a reference",
                        span,
                    ));
                }
                if via_index {
                    return Err(BytecodeError::new(
                        "cannot move a non-Copy value out through indexing",
                        span,
                    ));
                }
                if origin == ModuleSlotOrigin::Static {
                    return Err(BytecodeError::new(
                        "cannot move a non-Copy value out of a static",
                        span,
                    ));
                }
                if let Some(h) = header
                    && !unsafe { BorrowHeader::can_move(h) }
                {
                    return Err(BytecodeError::new(
                        "cannot move local while it is referenced",
                        span,
                    ));
                }
                if unsafe { raw_ops::has_active_dynamic_borrows(ptr, layout_id, layouts) } {
                    return Err(BytecodeError::new(
                        "cannot move local while it is referenced",
                        span,
                    ));
                }
                unsafe {
                    if let Some((f, bs)) = flags
                        && layout.drop_bits > 0
                    {
                        raw_ops::bits_clear_range(f, bs, layout.drop_bits);
                    }
                    if layout.size > 0 {
                        ptr::copy_nonoverlapping(ptr, dst_ptr, layout.size as usize);
                    }
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            PlaceCursor::Dynamic {
                reference,
                root_depth,
                mutable,
                ..
            } => {
                let effective = if reference.mutable != mutable {
                    Rc::new(
                        reference
                            .reborrow(mutable)
                            .map_err(|msg| BytecodeError::new(msg, span))?,
                    )
                } else {
                    reference
                };
                let value = match effective
                    .copy_native()
                    .map_err(|msg| BytecodeError::new(msg, span))?
                {
                    Some(value) => value,
                    None => effective
                        .read()
                        .map_err(|msg| BytecodeError::new(msg, span))?,
                };
                unsafe {
                    bridge::value_to_slot_with_depth(
                        value,
                        dst_ptr,
                        dst.layout_id,
                        self.linked,
                        root_depth,
                    )
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
        }
    }

    pub(super) fn exec_store_place(
        &mut self,
        base: *mut u8,
        plan: &FramePlan,
        place: &CompiledPlace,
        src: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };

        // Fast path: single DynamicIndex step directly on a `Vec<T>` local.
        if place.steps.len() == 1
            && let CompiledPlaceStep::DynamicIndex { index_off, .. } = place.steps[0]
        {
            let layouts = self.layouts();
            let resolved = self.resolve_local(base, plan, place.local as usize, span)?;
            if !resolved.mutable {
                return Err(BytecodeError::new(
                    "cannot assign through immutable local",
                    span,
                ));
            }
            self.check_local_initialized(&resolved, span)?;
            if let VmLayoutKind::VmCollection {
                kind: VmCollectionKind::Vec,
                entry_layout: Some(elem_layout),
                ..
            } = layouts.get(resolved.layout_id).kind
                && elem_layout == src.layout_id
            {
                let index = unsafe { ptr::read(base.add(index_off as usize).cast::<usize>()) };
                let col = unsafe { &*resolved.ptr.cast::<VmCollection>() };
                let cell = col.cell();
                cell.check_element_write()
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let elem_ptr = {
                    let RawCollectionData::Vec(buf) = (unsafe { &*cell.data.get() }) else {
                        unreachable!()
                    };
                    if index >= buf.len() {
                        return Err(BytecodeError::new(
                            format!("sequence index {index} is out of bounds"),
                            span,
                        ));
                    }
                    unsafe { buf.elem_ptr(index) }
                };
                if unsafe { raw_ops::has_active_dynamic_borrows(elem_ptr, elem_layout, layouts) } {
                    return Err(BytecodeError::new(
                        "cannot replace a value while part of it is referenced",
                        span,
                    ));
                }
                unsafe {
                    raw_ops::check_no_ref_escape(src_ptr, src.layout_id, resolved.depth, layouts)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                    raw_ops::drop_fully_initialized(elem_ptr, elem_layout, layouts);
                    self.move_reg_into(base, src, elem_ptr);
                }
                return Ok(());
            }
            if let VmLayoutKind::Sequence { .. } = layouts.get(resolved.layout_id).kind {
                unsafe {
                    raw_ops::check_no_ref_escape(src_ptr, src.layout_id, resolved.depth, layouts)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                }
                let index = unsafe { ptr::read(base.add(index_off as usize).cast::<usize>()) };
                let value = unsafe { &*resolved.ptr.cast::<Value>() };
                if let Value::Dynamic(object) = value {
                    let elem = unsafe {
                        bridge::slot_to_value_mode(
                            src_ptr,
                            src.layout_id,
                            SlotReadMode::Move,
                            self.linked,
                        )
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
                    dynamic_sequence::replace_item(object, index, elem)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                    return Ok(());
                }
            }
        }

        let cursor = self.walk_place(base, plan, place, true, span)?;
        let layouts = self.layouts();
        match cursor {
            PlaceCursor::Direct {
                ptr,
                layout_id,
                flags,
                header,
                mutable,
                depth,
                via_index,
                container_lease,
                ..
            } => {
                if !mutable {
                    return Err(BytecodeError::new(
                        "cannot assign through immutable local",
                        span,
                    ));
                }
                if let Some(lease) = &container_lease
                    && let Some(cell) = &lease.cell
                    && let Err(msg) = cell.check_element_write()
                {
                    return Err(BytecodeError::new(msg, span));
                }
                if let Some(h) = header
                    && !unsafe { BorrowHeader::can_overwrite(h) }
                {
                    return Err(BytecodeError::new(
                        "cannot replace a value while part of it is referenced",
                        span,
                    ));
                }
                unsafe {
                    raw_ops::check_no_ref_escape(src_ptr, src.layout_id, depth, layouts)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                }
                let layout = layouts.get(layout_id);
                if let Some((f, bs)) = flags
                    && !via_index
                {
                    if layout.drop_bits > 0
                        && unsafe { raw_ops::bits_any_set(f, bs, layout.drop_bits) }
                    {
                        if unsafe { raw_ops::has_active_dynamic_borrows(ptr, layout_id, layouts) } {
                            return Err(BytecodeError::new(
                                "cannot replace a value while part of it is referenced",
                                span,
                            ));
                        }
                        unsafe { raw_ops::drop_in_place(ptr, layout_id, f, bs, layouts) };
                    }
                    unsafe {
                        self.move_reg_into(base, src, ptr);
                        if layout.drop_bits > 0 {
                            raw_ops::bits_set_range(f, bs, layout.drop_bits);
                        }
                    }
                } else {
                    if unsafe { raw_ops::has_active_dynamic_borrows(ptr, layout_id, layouts) } {
                        return Err(BytecodeError::new(
                            "cannot replace a value while part of it is referenced",
                            span,
                        ));
                    }
                    unsafe {
                        raw_ops::drop_fully_initialized(ptr, layout_id, layouts);
                        self.move_reg_into(base, src, ptr);
                    }
                }
                Ok(())
            }
            PlaceCursor::Dynamic {
                reference,
                root_depth,
                mutable,
                ..
            } => {
                if !mutable || !reference.mutable {
                    return Err(BytecodeError::new(
                        "cannot assign through immutable local",
                        span,
                    ));
                }
                unsafe {
                    raw_ops::check_no_ref_escape(src_ptr, src.layout_id, root_depth, layouts)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                }
                let value = unsafe {
                    bridge::slot_to_value_mode(
                        src_ptr,
                        src.layout_id,
                        SlotReadMode::Move,
                        self.linked,
                    )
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
                reference
                    .write(value)
                    .map_err(|error| assign_error(error, span))
            }
        }
    }

    pub(super) fn exec_borrow_place(
        &mut self,
        base: *mut u8,
        plan: &FramePlan,
        dst: SlotRef,
        place: &CompiledPlace,
        mutable: bool,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let cursor = self.walk_place(base, plan, place, true, span)?;
        let layouts = self.layouts();
        let vm_ref = match cursor {
            PlaceCursor::Direct {
                ptr,
                layout_id,
                flags,
                header,
                mutable: path_mutable,
                depth,
                via_index,
                heap_guard,
                container_lease,
                ..
            } => {
                if mutable && !path_mutable {
                    return Err(BytecodeError::new(
                        "cannot mutably borrow through immutable local",
                        span,
                    ));
                }
                let layout = layouts.get(layout_id);
                if let Some((f, bs)) = flags
                    && layout.drop_bits > 0
                    && !via_index
                    && !unsafe { raw_ops::bits_all_set(f, bs, layout.drop_bits) }
                {
                    let msg = if unsafe { raw_ops::bits_any_set(f, bs, layout.drop_bits) } {
                        "use of partially moved local"
                    } else {
                        "use of moved or uninitialized local"
                    };
                    return Err(BytecodeError::new(msg, span));
                }
                let target = NonNull::new(ptr)
                    .ok_or_else(|| BytecodeError::new("null place borrow target", span))?;
                if let Some(lease) = container_lease {
                    VmRef::new_container(target, lease, mutable)
                } else if let Some(guard) = heap_guard {
                    VmRef::new_heap_temp(target, guard, mutable)
                } else if header.is_none() && depth == BorrowHeader::STATIC_DEPTH && !mutable {
                    VmRef::new_static(target)
                } else {
                    let h = header.ok_or_else(|| {
                        BytecodeError::new("borrowed place is missing a BorrowHeader slot", span)
                    })?;
                    unsafe {
                        VmRef::new_stack(target, h, mutable)
                            .map_err(|msg| BytecodeError::new(msg, span))?
                    }
                }
            }
            PlaceCursor::Dynamic {
                reference,
                root_depth,
                root_header,
                mutable: path_mutable,
                ..
            } => {
                if mutable && (!path_mutable || !reference.mutable) {
                    return Err(BytecodeError::new(
                        "cannot mutably borrow through immutable local",
                        span,
                    ));
                }
                let effective = if reference.mutable != mutable {
                    Rc::new(
                        reference
                            .reborrow(mutable)
                            .map_err(|msg| BytecodeError::new(msg, span))?,
                    )
                } else {
                    reference
                };
                let guard = unsafe {
                    DynamicRefGuard::new(effective, root_depth, root_header)
                        .map_err(|msg| BytecodeError::new(msg, span))?
                };
                VmRef::new_dynamic(guard, mutable)
            }
        };
        unsafe {
            ptr::write(base.add(dst.byte_offset as usize).cast::<VmRef>(), vm_ref);
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }
}
