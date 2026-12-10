//! Tier 2 link and execution for `Clone` and `PartialEq` on `HashMap`, `BTreeMap`, `HashSet`, and `BTreeSet`.

use std::ptr;

use crate::image::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    containers::{
        VmCollectionKind,
        key_ops::{CloneDispatch, EqDispatch},
    },
    vm_op::{DirectLocalBorrow, SlotRef},
};

use super::MapSetPlan;

fn is_map_or_set_kind(kind: VmCollectionKind) -> bool {
    matches!(
        kind,
        VmCollectionKind::HashMap
            | VmCollectionKind::HashSet
            | VmCollectionKind::BTreeMap
            | VmCollectionKind::BTreeSet
    )
}

pub(super) fn link_trait_call(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    if owner_name == "Clone" && member_name == "clone" && args.len() == 1 {
        let VmLayoutKind::VmRef { inner, .. } = layouts.get(args[0].layout_id).kind else {
            return None;
        };
        if inner == dst.layout_id
            && let VmLayoutKind::VmCollection {
                kind,
                entry_layout: Some(_),
                ..
            } = layouts.get(inner).kind
            && is_map_or_set_kind(kind)
        {
            return Some(MapSetPlan::CollectionClone {
                clone: CloneDispatch::resolve(dst.layout_id, layouts, module),
                fallback_import,
            });
        }
        return None;
    }
    if owner_name == "PartialEq" && member_name == "eq" && args.len() == 2 {
        if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) {
            return None;
        }
        let VmLayoutKind::VmRef { inner: a_inner, .. } = layouts.get(args[0].layout_id).kind else {
            return None;
        };
        let VmLayoutKind::VmRef { inner: b_inner, .. } = layouts.get(args[1].layout_id).kind else {
            return None;
        };
        if a_inner == b_inner
            && let VmLayoutKind::VmCollection {
                kind,
                entry_layout: Some(_),
                ..
            } = layouts.get(a_inner).kind
            && is_map_or_set_kind(kind)
        {
            return Some(MapSetPlan::CollectionEq {
                eq: EqDispatch::resolve(a_inner, layouts, module),
                fallback_import,
            });
        }
        return None;
    }
    None
}

pub(super) fn link_member_trait_call(
    expected_kind: VmCollectionKind,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    match member_name {
        "clone" if args.len() == 1 => {
            let VmLayoutKind::VmRef { inner, .. } = layouts.get(args[0].layout_id).kind else {
                return None;
            };
            if inner == dst.layout_id
                && matches!(
                    layouts.get(inner).kind,
                    VmLayoutKind::VmCollection {
                        kind,
                        entry_layout: Some(_),
                        ..
                    } if kind == expected_kind
                )
            {
                return Some(MapSetPlan::CollectionClone {
                    clone: CloneDispatch::resolve(dst.layout_id, layouts, module),
                    fallback_import,
                });
            }
            None
        }
        "eq" if args.len() == 2
            && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            let VmLayoutKind::VmRef { inner: a_inner, .. } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::VmRef { inner: b_inner, .. } = layouts.get(args[1].layout_id).kind
            else {
                return None;
            };
            if a_inner == b_inner
                && matches!(
                    layouts.get(a_inner).kind,
                    VmLayoutKind::VmCollection {
                        kind,
                        entry_layout: Some(_),
                        ..
                    } if kind == expected_kind
                )
            {
                return Some(MapSetPlan::CollectionEq {
                    eq: EqDispatch::resolve(a_inner, layouts, module),
                    fallback_import,
                });
            }
            None
        }
        _ => None,
    }
}

impl VirtualMachine<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_map_set_trait_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        plan: &MapSetPlan,
        args: &[SlotRef],
        direct_arg0: Option<DirectLocalBorrow>,
        direct_arg1: Option<DirectLocalBorrow>,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            MapSetPlan::CollectionClone {
                clone,
                fallback_import,
            } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let result = unsafe { clone.clone_raw(self, target, dst_ptr, span) };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                result?;
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            MapSetPlan::CollectionEq {
                eq,
                fallback_import,
            } => {
                let (Some((_, a_target)), Some((_, b_target))) = (
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?,
                    self.resolve_direct_ref(base, frame_depth, args[1], direct_arg1, false, span)?,
                ) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let same = if eq.is_builtin() {
                    Ok(unsafe { eq.eq_builtin(a_target, b_target) })
                } else {
                    unsafe { eq.eq_vm(self, a_target, b_target, span) }
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                self.drop_vm_ref_slot(base, args[1], direct_arg1);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), same?) };
                Ok(())
            }
            _ => unreachable!("non-trait plan routed to exec_map_set_trait_raw"),
        }
    }
}
