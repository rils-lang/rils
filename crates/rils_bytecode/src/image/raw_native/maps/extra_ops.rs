//! Tier 2 link and execution for map field iterators (`keys`, `values`, `values_mut`)
//! and ordered boundary pops (`pop_first`, `pop_last`).

use std::{ptr, rc::Rc};

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    containers::{
        ContainerBorrowLease, RawCollectionData, VmCollection, VmCollectionKind, VmCursor,
        VmCursorState,
    },
    raw_native::collections::extract_root_header,
    vm_op::{DirectLocalBorrow, SlotRef},
};

use super::{MapSetPlan, ref_to_map, ref_to_set};

pub(super) fn link_map_field_iter(
    expected_kind: VmCollectionKind,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    if args.len() != 1
        || !matches!(
            expected_kind,
            VmCollectionKind::HashMap | VmCollectionKind::BTreeMap
        )
    {
        return None;
    }
    let (is_key, mutable) = match member_name {
        "keys" => (true, false),
        "values" => (false, false),
        "values_mut" => (false, true),
        _ => return None,
    };
    let info = ref_to_map(args[0], mutable, expected_kind, layouts)?;
    let VmLayoutKind::VmCursor {
        item_layout: Some(item_layout),
        ..
    } = layouts.get(dst.layout_id).kind
    else {
        return None;
    };
    let expected_inner = if is_key {
        info.key_layout
    } else {
        info.val_layout
    };
    if !matches!(
        layouts.get(item_layout).kind,
        VmLayoutKind::VmRef { mutable: m, inner } if m == mutable && inner == expected_inner
    ) {
        return None;
    }
    let field_offset = if is_key {
        info.key_offset
    } else {
        info.val_offset
    };
    match expected_kind {
        VmCollectionKind::HashMap => Some(MapSetPlan::HashMapFieldIter {
            field_offset,
            mutable,
            fallback_import,
        }),
        VmCollectionKind::BTreeMap => Some(MapSetPlan::BTreeMapFieldIter {
            field_offset,
            mutable,
            fallback_import,
        }),
        _ => None,
    }
}

pub(super) fn link_ordered_pop_boundary(
    expected_kind: VmCollectionKind,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    if args.len() != 1 {
        return None;
    }
    let first = match member_name {
        "pop_first" => true,
        "pop_last" => false,
        _ => return None,
    };
    let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
        return None;
    };
    match expected_kind {
        VmCollectionKind::BTreeMap => {
            let info = ref_to_map(args[0], true, VmCollectionKind::BTreeMap, layouts)?;
            if item != info.entry_layout {
                return None;
            }
            Some(MapSetPlan::OrderedPopBoundary {
                first,
                opt_item_offset: item_offset,
                fallback_import,
            })
        }
        VmCollectionKind::BTreeSet => {
            let entry_layout = ref_to_set(args[0], true, VmCollectionKind::BTreeSet, layouts)?;
            if item != entry_layout {
                return None;
            }
            Some(MapSetPlan::OrderedPopBoundary {
                first,
                opt_item_offset: item_offset,
                fallback_import,
            })
        }
        _ => None,
    }
}

impl VirtualMachine<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_ordered_pop_boundary_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        first: bool,
        opt_item_offset: u32,
        fallback_import: u32,
        args: &[SlotRef],
        direct_arg0: Option<DirectLocalBorrow>,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let Some((_, target)) =
            self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
        else {
            return self.exec_call_native(base, dst, fallback_import, args, span);
        };
        let cell = unsafe { &*target.cast::<VmCollection>() }.cell();
        if let Err(msg) = cell.check_structural_mutation() {
            self.drop_vm_ref_slot(base, args[0], direct_arg0);
            return Err(BytecodeError::new(msg, span));
        }
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        let ordered = match unsafe { &mut *cell.data.get() } {
            RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
            _ => unreachable!("expected BTreeMap/BTreeSet in OrderedPopBoundary"),
        };
        if ordered.len() == 0 {
            unsafe { *dst_ptr = 0u8 };
        } else {
            let (chunk_idx, elem_idx) = if first {
                (0, 0)
            } else {
                let last_chunk = ordered.chunks.len() - 1;
                (last_chunk, ordered.chunks[last_chunk].len() - 1)
            };
            unsafe {
                *dst_ptr = 1u8;
                ordered.remove_at(
                    chunk_idx,
                    elem_idx,
                    dst_ptr.add(opt_item_offset as usize),
                    &cell.layouts,
                );
                self.mark_slot_init(base, dst);
            }
        }
        self.drop_vm_ref_slot(base, args[0], direct_arg0);
        Ok(())
    }
    pub(super) fn exec_map_field_iter_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: &MapSetPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        let (is_ordered, field_offset, mutable, fallback_import) = match plan {
            MapSetPlan::HashMapFieldIter {
                field_offset,
                mutable,
                fallback_import,
            } => (false, *field_offset, *mutable, *fallback_import),
            MapSetPlan::BTreeMapFieldIter {
                field_offset,
                mutable,
                fallback_import,
            } => (true, *field_offset, *mutable, *fallback_import),
            _ => unreachable!("non-field-iter plan routed to exec_map_field_iter_raw"),
        };
        let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
            return self.exec_call_native(base, dst, fallback_import, args, span);
        };
        if mutable && !vm_ref.is_mutable() {
            self.exec_drop_register(base, args[0]);
            return Err(BytecodeError::new(
                "cannot mutably borrow through an immutable reference",
                span,
            ));
        }
        let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
        let root_depth = unsafe { vm_ref.frame_depth() };
        let root_header = extract_root_header(vm_ref);
        let lease = unsafe { ContainerBorrowLease::new(cell, !mutable, root_depth, root_header) }
            .map_err(|msg| BytecodeError::new(msg, span));
        self.exec_drop_register(base, args[0]);
        let state = if is_ordered {
            VmCursorState::OrderedMapFieldBorrow {
                lease: lease?,
                chunk_idx: 0,
                elem_idx: 0,
                field_offset,
                mutable,
            }
        } else {
            VmCursorState::MapFieldBorrow {
                lease: lease?,
                index: 0,
                field_offset,
                mutable,
            }
        };
        let cursor = VmCursor::new(state);
        unsafe {
            ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }
}
