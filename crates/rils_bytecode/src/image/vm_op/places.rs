//! Place compilation, static Copy field offset folding, and layout compatibility checks.

use rils_native::LayoutId;

use crate::source::Span;

use super::{CompiledPlace, CompiledPlaceStep, MapIndexKind, SlotRef, VmOp};
use crate::image::{
    BytecodeError, BytecodeModule, BytecodePlace, BytecodeProjection, FramePlan, LayoutTable,
    LocalStorageKind, VmLayoutKind,
    containers::{
        VmCollectionKind,
        key_ops::{EqDispatch, HashDispatch, OrdDispatch},
    },
};

/// Folds inline unborrowed static field projections of Copy or single-header-bit structs/tuples.
pub(super) fn try_fold_take_place(
    place: &CompiledPlace,
    dst: SlotRef,
    place_layout: Option<LayoutId>,
    plan: &FramePlan,
    layouts: &LayoutTable,
) -> Option<VmOp> {
    let leaf_layout_id = place_layout?;
    if leaf_layout_id != dst.layout_id {
        return None;
    }
    let slot = plan.local_slots[place.local as usize];
    if slot.storage_kind != LocalStorageKind::Inline {
        return None;
    }
    let root_layout = layouts.get(slot.layout_id);
    let leaf_layout = layouts.get(leaf_layout_id);
    if !leaf_layout.is_bitwise_copy() {
        return None;
    }

    // Single-step `Vec<T>[idx]` on an inline `Vec<T>` local for 4B/8B bitwise-Copy elements.
    if place.steps.len() == 1
        && dst.drop_bit_len == 0
        && slot.drop_bit_len == 1
        && let CompiledPlaceStep::DynamicIndex { index_off } = place.steps[0]
        && let VmLayoutKind::VmCollection {
            kind: VmCollectionKind::Vec,
            entry_layout: Some(elem_layout),
            ..
        } = root_layout.kind
        && elem_layout == dst.layout_id
        && let (Ok(dst_off), Ok(vec_off), Ok(idx_off)) = (
            u16::try_from(dst.byte_offset),
            u16::try_from(slot.byte_offset),
            u16::try_from(index_off),
        )
    {
        return match leaf_layout.size {
            4 => Some(VmOp::VecGet4 {
                dst_off,
                vec_off,
                idx_off,
                alive_bit: slot.drop_bit_start,
            }),
            8 => Some(VmOp::VecGet8 {
                dst_off,
                vec_off,
                idx_off,
                alive_bit: slot.drop_bit_start,
            }),
            _ => None,
        };
    }

    if slot.borrow_header_index != u16::MAX {
        return None;
    }

    let mut total_offset = 0u32;
    for step in &place.steps {
        let CompiledPlaceStep::Field { offset, .. } = step else {
            return None;
        };
        total_offset = total_offset.checked_add(*offset)?;
    }
    let src_off = slot.byte_offset.checked_add(total_offset)?;

    if root_layout.is_bitwise_copy() {
        return Some(copy_bitwise_op(dst.byte_offset, src_off, leaf_layout.size));
    }

    // Non-Copy struct/tuple with a single whole-alive header bit and a single static Copy field step.
    if root_layout.drop_bits == 1
        && place.steps.len() == 1
        && matches!(
            place.steps[0],
            CompiledPlaceStep::Field {
                parent_has_header_bit: true,
                ..
            }
        )
    {
        return match leaf_layout.size {
            4 => Some(VmOp::LoadFieldChecked4 {
                dst_off: dst.byte_offset,
                src_off,
                alive_bit: u32::from(slot.drop_bit_start),
            }),
            8 => Some(VmOp::LoadFieldChecked8 {
                dst_off: dst.byte_offset,
                src_off,
                alive_bit: u32::from(slot.drop_bit_start),
            }),
            _ => None,
        };
    }

    None
}

/// Folds inline unborrowed mutable static field writes into Copy structs/tuples.
pub(super) fn try_fold_store_place(
    place: &CompiledPlace,
    src: SlotRef,
    place_layout: Option<LayoutId>,
    plan: &FramePlan,
    layouts: &LayoutTable,
) -> Option<VmOp> {
    let leaf_layout_id = place_layout?;
    if leaf_layout_id != src.layout_id {
        return None;
    }
    let local = place.local as usize;
    if !plan.local_mutability[local] {
        return None;
    }
    let slot = plan.local_slots[local];
    if slot.storage_kind != LocalStorageKind::Inline || slot.borrow_header_index != u16::MAX {
        return None;
    }
    let root_layout = layouts.get(slot.layout_id);
    let leaf_layout = layouts.get(leaf_layout_id);
    if !root_layout.is_bitwise_copy() || !leaf_layout.is_bitwise_copy() {
        return None;
    }

    let mut total_offset = 0u32;
    for step in &place.steps {
        let CompiledPlaceStep::Field { offset, .. } = step else {
            return None;
        };
        total_offset = total_offset.checked_add(*offset)?;
    }
    let dst_off = slot.byte_offset.checked_add(total_offset)?;
    Some(copy_bitwise_op(dst_off, src.byte_offset, leaf_layout.size))
}

/// Folds `TakePlace` through an inline `VmRef` local (`[DerefRef, Field*]`) with a 4B/8B
/// bitwise-Copy leaf into `DerefFieldCopy4` / `DerefFieldCopy8`, preserving `place_idx` for rare
/// `Dynamic` fallback.
pub(super) fn try_fold_deref_take_place(
    place: &CompiledPlace,
    place_idx: u32,
    dst: SlotRef,
    place_layout: Option<LayoutId>,
    plan: &FramePlan,
    layouts: &LayoutTable,
) -> Option<VmOp> {
    let leaf_layout_id = place_layout?;
    if leaf_layout_id != dst.layout_id || dst.drop_bit_len != 0 {
        return None;
    }
    let slot = plan.local_slots[place.local as usize];
    if slot.storage_kind != LocalStorageKind::Inline
        || slot.borrow_header_index != u16::MAX
        || slot.drop_bit_len != 1
    {
        return None;
    }
    if !matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::VmRef { .. }) {
        return None;
    }
    let leaf_layout = layouts.get(leaf_layout_id);
    if !leaf_layout.is_bitwise_copy() || leaf_layout.contains_refs() {
        return None;
    }
    if !matches!(
        place.steps.first(),
        Some(CompiledPlaceStep::DerefRef { .. })
    ) {
        return None;
    }
    let mut total_offset = 0u32;
    for step in &place.steps[1..] {
        let CompiledPlaceStep::Field { offset, .. } = step else {
            return None;
        };
        total_offset = total_offset.checked_add(*offset)?;
    }
    let dst_off = u16::try_from(dst.byte_offset).ok()?;
    let ref_off = u16::try_from(slot.byte_offset).ok()?;
    let field_off = u16::try_from(total_offset).ok()?;
    let place_idx = u16::try_from(place_idx).ok()?;
    if place_idx == u16::MAX {
        return None;
    }
    match leaf_layout.size {
        4 => Some(VmOp::DerefFieldCopy4 {
            dst_off,
            ref_off,
            field_off,
            alive_bit: slot.drop_bit_start,
            place_idx,
        }),
        8 => Some(VmOp::DerefFieldCopy8 {
            dst_off,
            ref_off,
            field_off,
            alive_bit: slot.drop_bit_start,
            place_idx,
        }),
        _ => None,
    }
}

/// Folds `StorePlace` through an inline `&mut T` local (`[DerefRef, Field*]`) with a 4B/8B
/// bitwise-Copy leaf into `StoreDerefFieldCopy4` / `StoreDerefFieldCopy8`.
pub(super) fn try_fold_deref_store_place(
    place: &CompiledPlace,
    place_idx: u32,
    src: SlotRef,
    place_layout: Option<LayoutId>,
    plan: &FramePlan,
    layouts: &LayoutTable,
) -> Option<VmOp> {
    let leaf_layout_id = place_layout?;
    if leaf_layout_id != src.layout_id || src.drop_bit_len != 0 {
        return None;
    }
    let slot = plan.local_slots[place.local as usize];
    if slot.storage_kind != LocalStorageKind::Inline
        || slot.borrow_header_index != u16::MAX
        || slot.drop_bit_len != 1
    {
        return None;
    }
    if !matches!(
        layouts.get(slot.layout_id).kind,
        VmLayoutKind::VmRef { mutable: true, .. }
    ) {
        return None;
    }
    let leaf_layout = layouts.get(leaf_layout_id);
    if !leaf_layout.is_bitwise_copy() || leaf_layout.contains_refs() {
        return None;
    }
    if !matches!(
        place.steps.first(),
        Some(CompiledPlaceStep::DerefRef { .. })
    ) {
        return None;
    }
    let mut total_offset = 0u32;
    for step in &place.steps[1..] {
        let CompiledPlaceStep::Field { offset, .. } = step else {
            return None;
        };
        total_offset = total_offset.checked_add(*offset)?;
    }
    let ref_off = u16::try_from(slot.byte_offset).ok()?;
    let src_off = u16::try_from(src.byte_offset).ok()?;
    let field_off = u16::try_from(total_offset).ok()?;
    let place_idx = u16::try_from(place_idx).ok()?;
    if place_idx == u16::MAX {
        return None;
    }
    match leaf_layout.size {
        4 => Some(VmOp::StoreDerefFieldCopy4 {
            ref_off,
            src_off,
            field_off,
            alive_bit: slot.drop_bit_start,
            place_idx,
        }),
        8 => Some(VmOp::StoreDerefFieldCopy8 {
            ref_off,
            src_off,
            field_off,
            alive_bit: slot.drop_bit_start,
            place_idx,
        }),
        _ => None,
    }
}

pub(super) fn ensure_layouts_compatible(
    src: LayoutId,
    dst: LayoutId,
    layouts: &LayoutTable,
    span: Span,
) -> Result<(), BytecodeError> {
    if src == dst {
        return Ok(());
    }
    let src_layout = layouts.get(src);
    let dst_layout = layouts.get(dst);
    let compatible = match (&src_layout.kind, &dst_layout.kind) {
        (VmLayoutKind::StrRef, VmLayoutKind::StrRef) => true,
        (
            VmLayoutKind::SliceRef {
                mutable: src_mut,
                item: src_item,
                ..
            },
            VmLayoutKind::SliceRef {
                mutable: dst_mut,
                item: dst_item,
                ..
            },
        ) => src_item == dst_item && (!*dst_mut || *src_mut),
        (
            VmLayoutKind::VmRef {
                inner: src_inner, ..
            },
            VmLayoutKind::VmRef {
                inner: dst_inner, ..
            },
        ) => src_inner == dst_inner,
        (
            VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque,
            VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque,
        ) => true,
        _ => false,
    };
    if !compatible {
        return Err(BytecodeError::new(
            format!(
                "layout type mismatch: cannot transfer `{}` into `{}`",
                src_layout.ty, dst_layout.ty
            ),
            span,
        ));
    }
    Ok(())
}

pub(super) fn ensure_ref_layout(
    ref_layout: LayoutId,
    expected_inner: LayoutId,
    layouts: &LayoutTable,
    span: Span,
) -> Result<(), BytecodeError> {
    let VmLayoutKind::VmRef { inner, .. } = layouts.get(ref_layout).kind else {
        return Err(BytecodeError::new(
            format!(
                "expected reference layout, found `{}`",
                layouts.get(ref_layout).ty
            ),
            span,
        ));
    };
    ensure_layouts_compatible(expected_inner, inner, layouts, span)
}

pub(super) fn compile_place(
    place: &BytecodePlace,
    plan: &FramePlan,
    layouts: &LayoutTable,
    module: &BytecodeModule,
    span: Span,
) -> Result<(CompiledPlace, Option<LayoutId>), BytecodeError> {
    let mut cur_layout = Some(plan.local_slots[place.local].layout_id);
    let mut steps = Vec::with_capacity(place.projections.len());
    for projection in &place.projections {
        if matches!(projection, BytecodeProjection::Deref) {
            match cur_layout {
                Some(id) => {
                    let VmLayoutKind::VmRef { inner, .. } = layouts.get(id).kind else {
                        return Err(BytecodeError::new(
                            format!(
                                "cannot dereference non-reference layout `{}`",
                                layouts.get(id).ty
                            ),
                            span,
                        ));
                    };
                    steps.push(CompiledPlaceStep::DerefRef {
                        inner_layout: inner,
                    });
                    cur_layout = Some(inner);
                }
                None => {
                    steps.push(CompiledPlaceStep::DerefRef {
                        inner_layout: LayoutId(0),
                    });
                }
            }
            continue;
        }
        while let Some(id) = cur_layout
            && let VmLayoutKind::VmRef { inner, .. } = layouts.get(id).kind
        {
            steps.push(CompiledPlaceStep::DerefRef {
                inner_layout: inner,
            });
            cur_layout = Some(inner);
        }
        let Some(id) = cur_layout else {
            match projection {
                BytecodeProjection::Field(name) => {
                    steps.push(CompiledPlaceStep::DynamicField { name: name.clone() });
                }
                BytecodeProjection::Index(reg_index) => {
                    let index_off = plan.register_slots[*reg_index].byte_offset;
                    steps.push(CompiledPlaceStep::DynamicIndex { index_off });
                }
                _ => {
                    return Err(BytecodeError::new(
                        "cannot apply static projection after dynamic field step",
                        span,
                    ));
                }
            }
            continue;
        };
        let layout = layouts.get(id);
        match projection {
            BytecodeProjection::Deref => unreachable!(),
            BytecodeProjection::RecordField { type_id, index } => match &layout.kind {
                VmLayoutKind::Record {
                    type_id: actual_tid,
                    fields,
                    has_header_bit,
                    ..
                } => {
                    if actual_tid != type_id {
                        return Err(BytecodeError::new(
                            format!("record field projection type mismatch on `{}`", layout.ty),
                            span,
                        ));
                    }
                    let field = fields.get(*index).ok_or_else(|| {
                        BytecodeError::new(
                            format!("field index {index} out of bounds for `{}`", layout.ty),
                            span,
                        )
                    })?;
                    steps.push(CompiledPlaceStep::Field {
                        field_index: *index as u32,
                        offset: field.offset,
                        layout_id: field.layout_id,
                        drop_bit_offset: field.drop_bit_offset,
                        borrow_node_delta: field.borrow_node_offset,
                        parent_has_header_bit: *has_header_bit,
                    });
                    cur_layout = Some(field.layout_id);
                }
                _ => {
                    return Err(BytecodeError::new(
                        format!("cannot project record field {index} on `{}`", layout.ty),
                        span,
                    ));
                }
            },
            BytecodeProjection::TupleField(index) => match &layout.kind {
                VmLayoutKind::Tuple {
                    fields,
                    has_header_bit,
                } => {
                    let field = fields.get(*index).ok_or_else(|| {
                        BytecodeError::new(
                            format!("field index {index} out of bounds for `{}`", layout.ty),
                            span,
                        )
                    })?;
                    steps.push(CompiledPlaceStep::Field {
                        field_index: *index as u32,
                        offset: field.offset,
                        layout_id: field.layout_id,
                        drop_bit_offset: field.drop_bit_offset,
                        borrow_node_delta: field.borrow_node_offset,
                        parent_has_header_bit: *has_header_bit,
                    });
                    cur_layout = Some(field.layout_id);
                }
                _ => {
                    return Err(BytecodeError::new(
                        format!("cannot project tuple field {index} on `{}`", layout.ty),
                        span,
                    ));
                }
            },
            BytecodeProjection::Field(name) => match &layout.kind {
                VmLayoutKind::Record {
                    fields,
                    has_header_bit,
                    ..
                }
                | VmLayoutKind::Tuple {
                    fields,
                    has_header_bit,
                } => {
                    let (field_index, field) = fields
                        .iter()
                        .enumerate()
                        .find(|(_, f)| f.name == *name)
                        .ok_or_else(|| {
                            BytecodeError::new(
                                format!("unknown field `{name}` on `{}`", layout.ty),
                                span,
                            )
                        })?;
                    steps.push(CompiledPlaceStep::Field {
                        field_index: field_index as u32,
                        offset: field.offset,
                        layout_id: field.layout_id,
                        drop_bit_offset: field.drop_bit_offset,
                        borrow_node_delta: field.borrow_node_offset,
                        parent_has_header_bit: *has_header_bit,
                    });
                    cur_layout = Some(field.layout_id);
                }
                _ => {
                    steps.push(CompiledPlaceStep::DynamicField { name: name.clone() });
                    cur_layout = None;
                }
            },
            BytecodeProjection::Index(reg_index) => {
                let index_off = plan.register_slots[*reg_index].byte_offset;
                match &layout.kind {
                    VmLayoutKind::Array {
                        item,
                        length,
                        stride,
                        per_elem_borrow,
                    } => {
                        let item_entry = layouts.get(*item);
                        steps.push(CompiledPlaceStep::ArrayIndex {
                            index_off,
                            item_layout: *item,
                            length: *length,
                            stride: *stride,
                            per_elem_drop: *length <= 64 && item_entry.drop_bits > 0,
                            elem_borrow_nodes: item_entry.borrow_nodes,
                            per_elem_borrow: *per_elem_borrow,
                        });
                        cur_layout = Some(*item);
                    }
                    VmLayoutKind::SliceRef { item, stride, .. } => {
                        steps.push(CompiledPlaceStep::SliceIndex {
                            index_off,
                            item_layout: *item,
                            stride: *stride,
                        });
                        cur_layout = Some(*item);
                    }
                    VmLayoutKind::Slice { item } => {
                        steps.push(CompiledPlaceStep::DynamicIndex { index_off });
                        cur_layout = Some(*item);
                    }
                    VmLayoutKind::Sequence { item_type } => {
                        let item_layout = item_type.as_ref().and_then(|ty| layouts.layout_id(ty));
                        steps.push(CompiledPlaceStep::DynamicIndex { index_off });
                        cur_layout = item_layout;
                    }
                    VmLayoutKind::VmCollection {
                        kind: kind @ (VmCollectionKind::HashMap | VmCollectionKind::BTreeMap),
                        entry_layout: Some(entry_layout),
                        key_layout: Some(key_layout),
                        val_layout: Some(val_layout),
                        ..
                    } => {
                        let VmLayoutKind::Tuple { fields, .. } = &layouts.get(*entry_layout).kind
                        else {
                            return Err(BytecodeError::new(
                                format!("invalid map entry layout for `{}`", layout.ty),
                                span,
                            ));
                        };
                        if fields.len() != 2 {
                            return Err(BytecodeError::new(
                                format!("invalid map entry tuple for `{}`", layout.ty),
                                span,
                            ));
                        }
                        let index_slot = plan.register_slots[*reg_index];
                        let str_ref_key = match layouts.get(index_slot.layout_id).kind {
                            VmLayoutKind::StrRef
                                if matches!(
                                    layouts.get(*key_layout).kind,
                                    VmLayoutKind::String
                                ) =>
                            {
                                true
                            }
                            VmLayoutKind::VmRef { inner, .. } if inner == *key_layout => false,
                            _ => {
                                return Err(BytecodeError::new(
                                    format!(
                                        "invalid index key layout `{}` for `{}`",
                                        layouts.get(index_slot.layout_id).ty,
                                        layout.ty
                                    ),
                                    span,
                                ));
                            }
                        };
                        let map_kind = match kind {
                            VmCollectionKind::HashMap => Box::new(MapIndexKind::HashMap {
                                hash: HashDispatch::resolve(*key_layout, layouts, module),
                                eq: EqDispatch::resolve(*key_layout, layouts, module),
                            }),
                            VmCollectionKind::BTreeMap => Box::new(MapIndexKind::BTreeMap {
                                ord: OrdDispatch::resolve(*key_layout, layouts, module),
                            }),
                            _ => unreachable!(),
                        };
                        steps.push(CompiledPlaceStep::MapIndex {
                            index_off,
                            index_layout: index_slot.layout_id,
                            key_offset: fields[0].offset,
                            val_offset: fields[1].offset,
                            val_layout: *val_layout,
                            str_ref_key,
                            kind: map_kind,
                        });
                        cur_layout = Some(*val_layout);
                    }
                    VmLayoutKind::VmCollection {
                        kind: VmCollectionKind::HashSet | VmCollectionKind::BTreeSet,
                        ..
                    } => {
                        return Err(BytecodeError::new(
                            format!("cannot index into `{}`", layout.ty),
                            span,
                        ));
                    }
                    VmLayoutKind::VmCollection {
                        entry_layout,
                        item_type,
                        ..
                    } => {
                        let item_layout = (*entry_layout)
                            .or_else(|| item_type.as_ref().and_then(|ty| layouts.layout_id(ty)));
                        steps.push(CompiledPlaceStep::DynamicIndex { index_off });
                        cur_layout = item_layout;
                    }
                    _ => {
                        return Err(BytecodeError::new(
                            format!("cannot index into `{}`", layout.ty),
                            span,
                        ));
                    }
                }
            }
        }
    }
    Ok((
        CompiledPlace {
            local: place.local as u32,
            steps: steps.into_boxed_slice(),
        },
        cur_layout,
    ))
}

#[inline]
pub(super) fn copy_bitwise_op(dst_off: u32, src_off: u32, size: u32) -> VmOp {
    match size {
        0 => VmOp::Nop,
        4 => VmOp::Copy4 { dst_off, src_off },
        8 => VmOp::Copy8 { dst_off, src_off },
        _ => VmOp::CopyBitwise {
            dst_off,
            src_off,
            size,
        },
    }
}
