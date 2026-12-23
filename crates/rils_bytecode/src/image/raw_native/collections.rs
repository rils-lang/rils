//! Tier 2 link-time specialized raw plans for `Vec<T>`, `VecDeque<T>`, and `BinaryHeap<T>`.

use std::{ptr, rc::Rc};

use rils_native::LayoutId;

use crate::image::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    borrow::{BorrowHeader, VmRef, VmRefKind},
    containers::{
        RawCollectionCell, RawCollectionData, VmCollection, VmCollectionKind,
        key_ops::{CloneDispatch, EqDispatch, OrdDispatch},
    },
    raw_ops,
    vm_op::{DirectLocalBorrow, SlotRef},
};

mod deque_heap;
mod heap_retain;
mod vec_ops;

pub(in crate::image) enum SeqCollectionPlan {
    New {
        kind: VmCollectionKind,
        entry_layout: LayoutId,
    },
    Len {
        fallback_import: u32,
    },
    IsEmpty {
        fallback_import: u32,
    },
    Clear {
        fallback_import: u32,
    },
    // --- Vec<T> ---
    VecWithCapacity {
        entry_layout: LayoutId,
    },
    VecCapacity {
        fallback_import: u32,
    },
    VecReserve {
        fallback_import: u32,
    },
    VecSwap {
        fallback_import: u32,
    },
    VecPush {
        check_refs: bool,
        fallback_import: u32,
    },
    VecPop {
        item_offset: u32,
        fallback_import: u32,
    },
    VecInsert {
        check_refs: bool,
        fallback_import: u32,
    },
    VecRemove {
        fallback_import: u32,
    },
    VecSwapRemove {
        fallback_import: u32,
    },
    VecTruncate {
        fallback_import: u32,
    },
    VecExtend {
        check_refs: bool,
        fallback_import: u32,
    },
    VecFromArray {
        elem_layout: LayoutId,
        length: usize,
        stride: u32,
    },
    VecContains {
        eq: EqDispatch,
        fallback_import: u32,
    },
    VecEq {
        eq: EqDispatch,
        fallback_import: u32,
    },
    CollectionClone {
        clone: CloneDispatch,
        fallback_import: u32,
    },
    VecIter {
        mutable: bool,
        fallback_import: u32,
    },
    VecIntoIter,
    // --- VecDeque<T> ---
    DequePushBack {
        check_refs: bool,
        fallback_import: u32,
    },
    DequePushFront {
        check_refs: bool,
        fallback_import: u32,
    },
    DequePopFront {
        item_offset: u32,
        fallback_import: u32,
    },
    DequePopBack {
        item_offset: u32,
        fallback_import: u32,
    },
    DequeFrontCloned {
        item_offset: u32,
        clone: CloneDispatch,
        fallback_import: u32,
    },
    DequeBackCloned {
        item_offset: u32,
        clone: CloneDispatch,
        fallback_import: u32,
    },
    DequeIntoIter,
    // --- BinaryHeap<T> ---
    HeapPush {
        check_refs: bool,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    HeapPop {
        item_offset: u32,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    HeapPeekCloned {
        item_offset: u32,
        clone: CloneDispatch,
        fallback_import: u32,
    },
    HeapRetain {
        ord: OrdDispatch,
        fallback_import: u32,
    },
    HeapIntoIter,
}

impl SeqCollectionPlan {
    #[inline]
    pub(in crate::image) fn is_non_reentrant(&self) -> bool {
        match self {
            Self::New { .. }
            | Self::Len { .. }
            | Self::IsEmpty { .. }
            | Self::Clear { .. }
            | Self::VecWithCapacity { .. }
            | Self::VecCapacity { .. }
            | Self::VecReserve { .. }
            | Self::VecSwap { .. }
            | Self::VecPush { .. }
            | Self::VecPop { .. }
            | Self::VecInsert { .. }
            | Self::VecRemove { .. }
            | Self::VecSwapRemove { .. }
            | Self::VecTruncate { .. }
            | Self::VecExtend { .. }
            | Self::VecFromArray { .. }
            | Self::VecIter { .. }
            | Self::VecIntoIter
            | Self::DequePushBack { .. }
            | Self::DequePushFront { .. }
            | Self::DequePopFront { .. }
            | Self::DequePopBack { .. }
            | Self::DequeIntoIter
            | Self::HeapIntoIter => true,
            Self::VecContains { eq, .. } | Self::VecEq { eq, .. } => eq.is_builtin(),
            Self::CollectionClone { clone, .. }
            | Self::DequeFrontCloned { clone, .. }
            | Self::DequeBackCloned { clone, .. }
            | Self::HeapPeekCloned { clone, .. } => clone.is_builtin(),
            Self::HeapPush { ord, .. } | Self::HeapPop { ord, .. } => ord.is_builtin(),
            Self::HeapRetain { .. } => false,
        }
    }

    #[inline]
    pub(in crate::image) fn supports_direct_arg0(&self) -> bool {
        self.is_non_reentrant()
            && !matches!(
                self,
                Self::New { .. }
                    | Self::VecWithCapacity { .. }
                    | Self::VecFromArray { .. }
                    | Self::VecIter { .. }
                    | Self::VecIntoIter
                    | Self::DequeIntoIter
                    | Self::HeapIntoIter
            )
    }

    #[inline]
    pub(in crate::image) fn supports_direct_arg1(&self) -> bool {
        match self {
            Self::VecContains { eq, .. } | Self::VecEq { eq, .. } => eq.is_builtin(),
            _ => false,
        }
    }
}

pub(super) fn collection_layout(
    layout_id: LayoutId,
    layouts: &LayoutTable,
) -> Option<(VmCollectionKind, LayoutId)> {
    match layouts.get(layout_id).kind {
        VmLayoutKind::VmCollection {
            kind,
            entry_layout: Some(entry_layout),
            ..
        } => Some((kind, entry_layout)),
        _ => None,
    }
}

pub(super) fn ref_to_collection(
    slot: SlotRef,
    require_mut: bool,
    expected_kind: VmCollectionKind,
    layouts: &LayoutTable,
) -> Option<LayoutId> {
    let VmLayoutKind::VmRef { mutable, inner } = layouts.get(slot.layout_id).kind else {
        return None;
    };
    if require_mut && !mutable {
        return None;
    }
    let (kind, entry_layout) = collection_layout(inner, layouts)?;
    (kind == expected_kind).then_some(entry_layout)
}

pub(in crate::image) fn link_seq_collection(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<SeqCollectionPlan> {
    if owner_name == "Clone" && member_name == "clone" && args.len() == 1 {
        if let Some((kind @ (VmCollectionKind::Vec | VmCollectionKind::BinaryHeap), dst_elem)) =
            collection_layout(dst.layout_id, layouts)
            && let Some(elem) = ref_to_collection(args[0], false, kind, layouts)
            && elem == dst_elem
        {
            return Some(SeqCollectionPlan::CollectionClone {
                clone: CloneDispatch::resolve(dst.layout_id, layouts, module),
                fallback_import,
            });
        }
        return None;
    }
    let expected_kind = match owner_name {
        "Vec" => VmCollectionKind::Vec,
        "VecDeque" => VmCollectionKind::VecDeque,
        "BinaryHeap" => VmCollectionKind::BinaryHeap,
        _ => return None,
    };

    match member_name {
        "new" | "default" if args.is_empty() => {
            let (kind, entry_layout) = collection_layout(dst.layout_id, layouts)?;
            if kind == expected_kind {
                return Some(SeqCollectionPlan::New { kind, entry_layout });
            }
            None
        }
        "len"
            if args.len() == 1
                && ref_to_collection(args[0], false, expected_kind, layouts).is_some()
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                ) =>
        {
            Some(SeqCollectionPlan::Len { fallback_import })
        }
        "is_empty"
            if args.len() == 1
                && ref_to_collection(args[0], false, expected_kind, layouts).is_some()
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(SeqCollectionPlan::IsEmpty { fallback_import })
        }
        "clear"
            if args.len() == 1
                && ref_to_collection(args[0], true, expected_kind, layouts).is_some() =>
        {
            Some(SeqCollectionPlan::Clear { fallback_import })
        }
        "clone"
            if args.len() == 1
                && matches!(
                    expected_kind,
                    VmCollectionKind::Vec | VmCollectionKind::BinaryHeap
                ) =>
        {
            let elem = ref_to_collection(args[0], false, expected_kind, layouts)?;
            let (dst_kind, dst_elem) = collection_layout(dst.layout_id, layouts)?;
            if dst_kind == expected_kind && elem == dst_elem {
                return Some(SeqCollectionPlan::CollectionClone {
                    clone: CloneDispatch::resolve(dst.layout_id, layouts, module),
                    fallback_import,
                });
            }
            None
        }
        _ => match expected_kind {
            VmCollectionKind::Vec => {
                vec_ops::link_vec_specific(member_name, dst, args, layouts, module, fallback_import)
            }
            VmCollectionKind::VecDeque => deque_heap::link_deque_specific(
                member_name,
                dst,
                args,
                layouts,
                module,
                fallback_import,
            ),
            VmCollectionKind::BinaryHeap => deque_heap::link_heap_specific(
                member_name,
                dst,
                args,
                layouts,
                module,
                fallback_import,
            ),
            _ => None,
        },
    }
}

pub(in crate::image) struct IterBorrowGuard {
    cell: Rc<RawCollectionCell>,
}

impl IterBorrowGuard {
    pub(in crate::image) fn acquire(
        cell: &Rc<RawCollectionCell>,
        span: Span,
    ) -> Result<Self, BytecodeError> {
        cell.inc_iter_borrow()
            .map_err(|msg| BytecodeError::new(msg, span))?;
        Ok(Self {
            cell: Rc::clone(cell),
        })
    }
}

impl Drop for IterBorrowGuard {
    fn drop(&mut self) {
        self.cell.dec_iter_borrow();
    }
}

#[inline]
pub(super) fn extract_root_header(vm_ref: VmRef) -> Option<*const BorrowHeader> {
    match vm_ref.kind() {
        VmRefKind::Stack(h) => Some(h),
        VmRefKind::Container(lease) => unsafe { (*lease).root_header },
        VmRefKind::Static | VmRefKind::HeapTemp(_) | VmRefKind::Dynamic(_) => None,
    }
}

#[inline]
pub(super) fn extract_parent_lease(
    vm_ref: VmRef,
) -> Option<Rc<crate::image::containers::ContainerBorrowLease>> {
    match vm_ref.kind() {
        VmRefKind::Container(lease) => Some(unsafe {
            Rc::increment_strong_count(lease);
            Rc::from_raw(lease)
        }),
        _ => None,
    }
}

#[inline]
pub(super) unsafe fn take_collection_reg(base: *mut u8, slot: SlotRef) -> VmCollection {
    let col = unsafe { ptr::read(base.add(slot.byte_offset as usize).cast::<VmCollection>()) };
    if slot.drop_bit_len > 0 {
        unsafe {
            raw_ops::bits_clear_range(base.cast::<u64>(), slot.drop_bit_start, slot.drop_bit_len);
        }
    }
    col
}

impl VirtualMachine<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::image) fn exec_seq_collection_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        plan: &SeqCollectionPlan,
        args: &[SlotRef],
        direct_arg0: Option<DirectLocalBorrow>,
        direct_arg1: Option<DirectLocalBorrow>,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            SeqCollectionPlan::New { kind, entry_layout } => {
                let col = VmCollection::new_empty(
                    *kind,
                    *entry_layout,
                    Rc::clone(&self.linked.layout_table),
                );
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCollection>(), col);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            SeqCollectionPlan::Len { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let col = unsafe { &*target.cast::<VmCollection>() };
                let len = unsafe { &*col.cell().data.get() }.len();
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { ptr::write(dst_ptr.cast::<usize>(), len) };
                Ok(())
            }
            SeqCollectionPlan::IsEmpty { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let col = unsafe { &*target.cast::<VmCollection>() };
                let empty = unsafe { &*col.cell().data.get() }.is_empty();
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), empty) };
                Ok(())
            }
            SeqCollectionPlan::Clear { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    return Err(BytecodeError::new(msg, span));
                }
                let data = unsafe { &mut *cell.data.get() };
                match data {
                    RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => unsafe {
                        b.truncate(0, &cell.layouts)
                    },
                    RawCollectionData::Deque(d) => unsafe { d.clear(&cell.layouts) },
                    RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => {
                        t.clear(&cell.layouts)
                    }
                    RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => {
                        o.clear(&cell.layouts)
                    }
                }
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                Ok(())
            }
            SeqCollectionPlan::VecWithCapacity { .. }
            | SeqCollectionPlan::VecCapacity { .. }
            | SeqCollectionPlan::VecReserve { .. }
            | SeqCollectionPlan::VecSwap { .. }
            | SeqCollectionPlan::VecPush { .. }
            | SeqCollectionPlan::VecPop { .. }
            | SeqCollectionPlan::VecInsert { .. }
            | SeqCollectionPlan::VecRemove { .. }
            | SeqCollectionPlan::VecSwapRemove { .. }
            | SeqCollectionPlan::VecTruncate { .. }
            | SeqCollectionPlan::VecExtend { .. }
            | SeqCollectionPlan::VecFromArray { .. }
            | SeqCollectionPlan::VecContains { .. }
            | SeqCollectionPlan::VecEq { .. }
            | SeqCollectionPlan::CollectionClone { .. }
            | SeqCollectionPlan::VecIter { .. }
            | SeqCollectionPlan::VecIntoIter
            | SeqCollectionPlan::HeapIntoIter => self.exec_vec_raw(
                base,
                frame_depth,
                dst,
                plan,
                args,
                direct_arg0,
                direct_arg1,
                span,
            ),
            SeqCollectionPlan::HeapRetain {
                ord,
                fallback_import,
            } => self.exec_heap_retain_raw(base, dst, ord, *fallback_import, args, span),
            _ => self.exec_deque_heap_raw(base, frame_depth, dst, plan, args, direct_arg0, span),
        }
    }
}
