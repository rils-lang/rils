//! Initial lowering from verified `.rilsbc` v9 [`Instruction`]s to [`VmOp`] + [`ColdOp`].

use crate::{
    ast::BinaryOp,
    mir::MirFieldAccess,
    types::{FloatType, IntegerType},
};

use super::{
    CallDirectData, CallDirectFastData, CallNativeRawData, CallValueData, ColdOp, CompiledFunction,
    CompiledPlace, FastParamCopy, IterNextData, SlotRef, SwitchTable, VmOp, optimize,
    places::{
        compile_place, copy_bitwise_op, ensure_layouts_compatible, ensure_ref_layout,
        try_fold_deref_store_place, try_fold_deref_take_place, try_fold_store_place,
        try_fold_take_place,
    },
};
use crate::image::{
    BytecodeError, BytecodeFunction, BytecodeModule, Constant, FramePlan, Instruction, LayoutTable,
    LocalStorageKind, RuntimeType, VmLayoutKind, raw_native,
};

impl CompiledFunction {
    pub(in crate::image) fn compile(
        module: &BytecodeModule,
        function: &BytecodeFunction,
        frame_plans: &[FramePlan],
        fn_idx: usize,
        layouts: &LayoutTable,
    ) -> Result<Self, BytecodeError> {
        let plan = &frame_plans[fn_idx];
        let mut ops = Vec::with_capacity(function.instructions.len());
        let mut spans = Vec::with_capacity(function.instructions.len());
        let mut cold_ops: Vec<ColdOp> = Vec::new();
        let mut call_directs: Vec<CallDirectData> = Vec::new();
        let mut call_values: Vec<CallValueData> = Vec::new();
        let mut fast_calls: Vec<CallDirectFastData> = Vec::new();
        let mut fast_param_copies: Vec<FastParamCopy> = Vec::new();
        let mut raw_native_calls: Vec<CallNativeRawData> = Vec::new();
        let mut iter_nexts: Vec<IterNextData> = Vec::new();
        let mut return_slots: Vec<SlotRef> = Vec::new();
        let mut strings: Vec<String> = Vec::new();
        let mut i128_consts: Vec<i128> = Vec::new();
        let mut arg_lists: Vec<Box<[SlotRef]>> = Vec::new();
        let mut capture_lists: Vec<Box<[u32]>> = Vec::new();
        let mut switch_tables: Vec<SwitchTable> = Vec::new();
        let mut places: Vec<CompiledPlace> = Vec::new();
        let mut raw_natives: Vec<raw_native::RawNativePlan> = Vec::new();
        let mut next_temp_slot: u32 = 0;

        let reg = |index: usize| SlotRef::from_plan(plan.register_slots[index]);
        let mut push_cold = |cold: ColdOp| -> VmOp {
            let idx = cold_ops.len() as u32;
            cold_ops.push(cold);
            VmOp::Cold { idx }
        };
        let mut push_args = |regs: &[usize]| -> u32 {
            let idx = arg_lists.len() as u32;
            let slice = regs
                .iter()
                .map(|&r| SlotRef::from_plan(plan.register_slots[r]))
                .collect::<Vec<_>>()
                .into_boxed_slice();
            arg_lists.push(slice);
            idx
        };

        for item in &function.instructions {
            spans.push(item.span);
            let op = match &item.instruction {
                Instruction::LoadConstant {
                    destination,
                    constant,
                } => {
                    let dst = reg(*destination);
                    match &function.constants[*constant] {
                        Constant::Unit => VmOp::Nop,
                        Constant::Bool(v) => VmOp::LoadImm8 {
                            dst_off: dst.byte_offset,
                            val: u8::from(*v),
                        },
                        Constant::I8(v) => VmOp::LoadImm8 {
                            dst_off: dst.byte_offset,
                            val: *v as u8,
                        },
                        Constant::U8(v) => VmOp::LoadImm8 {
                            dst_off: dst.byte_offset,
                            val: *v,
                        },
                        Constant::I16(v) => VmOp::LoadImm16 {
                            dst_off: dst.byte_offset,
                            val: *v as u16,
                        },
                        Constant::U16(v) => VmOp::LoadImm16 {
                            dst_off: dst.byte_offset,
                            val: *v,
                        },
                        Constant::I32(v) => VmOp::LoadImm32 {
                            dst_off: dst.byte_offset,
                            val: *v as u32,
                        },
                        Constant::U32(v) => VmOp::LoadImm32 {
                            dst_off: dst.byte_offset,
                            val: *v,
                        },
                        Constant::F32(v) => VmOp::LoadImm32 {
                            dst_off: dst.byte_offset,
                            val: v.to_bits(),
                        },
                        Constant::Char(c) => VmOp::LoadImm32 {
                            dst_off: dst.byte_offset,
                            val: *c as u32,
                        },
                        Constant::I64(v) => VmOp::LoadImm64 {
                            dst_off: dst.byte_offset,
                            val: *v as u64,
                        },
                        Constant::U64(v) => VmOp::LoadImm64 {
                            dst_off: dst.byte_offset,
                            val: *v,
                        },
                        Constant::F64(v) => VmOp::LoadImm64 {
                            dst_off: dst.byte_offset,
                            val: v.to_bits(),
                        },
                        Constant::Isize(v) => {
                            if std::mem::size_of::<isize>() == 4 {
                                VmOp::LoadImm32 {
                                    dst_off: dst.byte_offset,
                                    val: (*v as i32) as u32,
                                }
                            } else {
                                VmOp::LoadImm64 {
                                    dst_off: dst.byte_offset,
                                    val: (*v as i64) as u64,
                                }
                            }
                        }
                        Constant::Usize(v) => {
                            if std::mem::size_of::<usize>() == 4 {
                                VmOp::LoadImm32 {
                                    dst_off: dst.byte_offset,
                                    val: *v as u32,
                                }
                            } else {
                                VmOp::LoadImm64 {
                                    dst_off: dst.byte_offset,
                                    val: *v as u64,
                                }
                            }
                        }
                        Constant::I128(v) => {
                            let idx = i128_consts.len() as u32;
                            i128_consts.push(*v);
                            VmOp::LoadImm128 {
                                dst_off: dst.byte_offset,
                                idx,
                            }
                        }
                        Constant::U128(v) => {
                            let idx = i128_consts.len() as u32;
                            i128_consts.push(*v as i128);
                            VmOp::LoadImm128 {
                                dst_off: dst.byte_offset,
                                idx,
                            }
                        }
                        Constant::String(s) => {
                            let str_idx = strings.len() as u32;
                            strings.push(s.clone());
                            if matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::StrRef) {
                                push_cold(ColdOp::LoadStrLit { dst, str_idx })
                            } else {
                                push_cold(ColdOp::LoadString { dst, str_idx })
                            }
                        }
                    }
                }
                Instruction::LoadFunction {
                    destination,
                    function: callee,
                } => push_cold(ColdOp::LoadFunction {
                    dst: reg(*destination),
                    function: *callee as u32,
                }),
                Instruction::BindMethod {
                    destination,
                    function: callee,
                    receiver,
                } => push_cold(ColdOp::BindMethod {
                    dst: reg(*destination),
                    function: *callee as u32,
                    receiver: reg(*receiver),
                }),
                Instruction::BorrowTemporary {
                    destination,
                    source,
                    mutable,
                } => {
                    let dst = reg(*destination);
                    let src = reg(*source);
                    ensure_ref_layout(dst.layout_id, src.layout_id, layouts, item.span)?;
                    let temp_slot = next_temp_slot;
                    next_temp_slot += 1;
                    push_cold(ColdOp::BorrowTemp {
                        dst,
                        src,
                        temp_slot,
                        mutable: *mutable,
                    })
                }
                Instruction::Reborrow {
                    destination,
                    source,
                    mutable,
                } => {
                    let dst = reg(*destination);
                    let src = reg(*source);
                    match (
                        &layouts.get(dst.layout_id).kind,
                        &layouts.get(src.layout_id).kind,
                    ) {
                        (VmLayoutKind::StrRef, VmLayoutKind::StrRef) if !*mutable => {}
                        (
                            VmLayoutKind::SliceRef { item: dst_item, .. },
                            VmLayoutKind::SliceRef { item: src_item, .. },
                        ) if dst_item == src_item => {}
                        (
                            VmLayoutKind::SliceRef { item: dst_item, .. },
                            VmLayoutKind::VmRef {
                                inner: src_inner, ..
                            },
                        ) if matches!(
                            layouts.get(*src_inner).kind,
                            VmLayoutKind::SliceRef { item: src_item, .. } if src_item == *dst_item
                        ) => {}
                        (
                            VmLayoutKind::VmRef {
                                inner: dst_inner, ..
                            },
                            VmLayoutKind::VmRef {
                                inner: src_inner, ..
                            },
                        ) => {
                            let effective_src = match layouts.get(*src_inner).kind {
                                VmLayoutKind::VmRef { inner: nested, .. }
                                    if *src_inner != *dst_inner =>
                                {
                                    nested
                                }
                                _ => *src_inner,
                            };
                            ensure_layouts_compatible(
                                effective_src,
                                *dst_inner,
                                layouts,
                                item.span,
                            )?;
                        }
                        _ => {
                            return Err(BytecodeError::new(
                                "reborrow requires compatible reference operand and destination layouts",
                                item.span,
                            ));
                        }
                    }
                    if !*mutable
                        && dst.drop_bit_len == 1
                        && dst.drop_bit_start < 0x8000
                        && src.drop_bit_len == 1
                        && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::StrRef)
                        && matches!(layouts.get(src.layout_id).kind, VmLayoutKind::StrRef)
                        && let (Ok(dst_off), Ok(src_off)) = (
                            u16::try_from(dst.byte_offset),
                            u16::try_from(src.byte_offset),
                        )
                    {
                        VmOp::CopyStrRef {
                            dst_off,
                            src_off,
                            dst_bit_clone: dst.drop_bit_start,
                            src_bit: src.drop_bit_start,
                        }
                    } else {
                        push_cold(ColdOp::Reborrow {
                            dst,
                            src,
                            mutable: *mutable,
                        })
                    }
                }
                Instruction::CoerceStr {
                    destination,
                    source,
                } => push_cold(ColdOp::CoerceStr {
                    dst: reg(*destination),
                    src: reg(*source),
                }),
                Instruction::CoerceSlice {
                    destination,
                    source,
                    mutable,
                } => push_cold(ColdOp::CoerceSlice {
                    dst: reg(*destination),
                    src: reg(*source),
                    mutable: *mutable,
                }),
                Instruction::CreateClosure {
                    destination,
                    function: callee,
                    captures,
                } => {
                    let captures_idx = capture_lists.len() as u32;
                    capture_lists.push(
                        captures
                            .iter()
                            .map(|&l| l as u32)
                            .collect::<Vec<_>>()
                            .into_boxed_slice(),
                    );
                    push_cold(ColdOp::CreateClosure {
                        dst: reg(*destination),
                        function: *callee as u32,
                        captures_idx,
                    })
                }
                Instruction::TakeLocal { destination, local } => {
                    let dst = reg(*destination);
                    let slot = plan.local_slots[*local];
                    ensure_layouts_compatible(slot.layout_id, dst.layout_id, layouts, item.span)?;
                    let layout = layouts.get(slot.layout_id);
                    if slot.storage_kind == LocalStorageKind::Inline
                        && layout.is_bitwise_copy()
                        && slot.layout_id == dst.layout_id
                    {
                        copy_bitwise_op(dst.byte_offset, slot.byte_offset, layout.size)
                    } else if slot.storage_kind == LocalStorageKind::Captured
                        && layout.is_bitwise_copy()
                        && layout.align <= 8
                        && layout.borrow_nodes <= 1
                        && slot.layout_id == dst.layout_id
                        && matches!(layout.size, 4 | 8)
                    {
                        if layout.size == 4 {
                            VmOp::LoadCapture4 {
                                dst_off: dst.byte_offset,
                                cap_off: slot.byte_offset,
                                alive_bit: u32::from(slot.drop_bit_start),
                            }
                        } else {
                            VmOp::LoadCapture8 {
                                dst_off: dst.byte_offset,
                                cap_off: slot.byte_offset,
                                alive_bit: u32::from(slot.drop_bit_start),
                            }
                        }
                    } else if slot.storage_kind == LocalStorageKind::Inline
                        && slot.borrow_header_index == u16::MAX
                        && slot.drop_bit_len == 1
                        && dst.drop_bit_len == 1
                        && slot.layout_id == dst.layout_id
                        && let VmLayoutKind::VmRef { mutable, .. } = layout.kind
                        && let (Ok(dst_off), Ok(src_off)) = (
                            u16::try_from(dst.byte_offset),
                            u16::try_from(slot.byte_offset),
                        )
                    {
                        if mutable {
                            VmOp::MoveVmRef {
                                dst_off,
                                src_off,
                                dst_bit: dst.drop_bit_start,
                                src_bit: slot.drop_bit_start,
                            }
                        } else {
                            VmOp::CloneVmRef {
                                dst_off,
                                src_off,
                                dst_bit: dst.drop_bit_start,
                                src_bit: slot.drop_bit_start,
                            }
                        }
                    } else if slot.storage_kind == LocalStorageKind::Inline
                        && slot.borrow_header_index == u16::MAX
                        && slot.drop_bit_len == 1
                        && dst.drop_bit_len == 1
                        && dst.drop_bit_start < 0x8000
                        && slot.layout_id == dst.layout_id
                        && matches!(layout.kind, VmLayoutKind::StrRef)
                        && let (Ok(dst_off), Ok(src_off)) = (
                            u16::try_from(dst.byte_offset),
                            u16::try_from(slot.byte_offset),
                        )
                    {
                        VmOp::CopyStrRef {
                            dst_off,
                            src_off,
                            dst_bit_clone: 0x8000 | dst.drop_bit_start,
                            src_bit: slot.drop_bit_start,
                        }
                    } else {
                        push_cold(ColdOp::TakeLocal {
                            dst,
                            local: *local as u32,
                        })
                    }
                }
                Instruction::InitLocal {
                    module_slot,
                    local,
                    source,
                } => {
                    let src = reg(*source);
                    let slot = plan.local_slots[*local];
                    ensure_layouts_compatible(src.layout_id, slot.layout_id, layouts, item.span)?;
                    let layout = layouts.get(slot.layout_id);
                    if module_slot.is_none()
                        && slot.storage_kind == LocalStorageKind::Inline
                        && layout.is_bitwise_copy()
                        && slot.layout_id == src.layout_id
                    {
                        copy_bitwise_op(slot.byte_offset, src.byte_offset, layout.size)
                    } else if module_slot.is_none()
                        && slot.storage_kind == LocalStorageKind::Inline
                        && slot.borrow_header_index == u16::MAX
                        && slot.drop_bit_len == 1
                        && src.drop_bit_len == 1
                        && slot.layout_id == src.layout_id
                        && matches!(layout.kind, VmLayoutKind::VmRef { .. })
                        && let (Ok(dst_off), Ok(src_off)) = (
                            u16::try_from(slot.byte_offset),
                            u16::try_from(src.byte_offset),
                        )
                    {
                        VmOp::MoveVmRef {
                            dst_off,
                            src_off,
                            dst_bit: slot.drop_bit_start,
                            src_bit: src.drop_bit_start,
                        }
                    } else if module_slot.is_none()
                        && slot.storage_kind == LocalStorageKind::Inline
                        && slot.borrow_header_index == u16::MAX
                        && slot.drop_bit_len == 1
                        && slot.drop_bit_start < 0x8000
                        && src.drop_bit_len == 1
                        && slot.layout_id == src.layout_id
                        && matches!(layout.kind, VmLayoutKind::StrRef)
                        && let (Ok(dst_off), Ok(src_off)) = (
                            u16::try_from(slot.byte_offset),
                            u16::try_from(src.byte_offset),
                        )
                    {
                        VmOp::CopyStrRef {
                            dst_off,
                            src_off,
                            dst_bit_clone: slot.drop_bit_start,
                            src_bit: src.drop_bit_start,
                        }
                    } else {
                        push_cold(ColdOp::InitLocal {
                            local: *local as u32,
                            src,
                            module_slot: module_slot.map_or(u32::MAX, |s| s as u32),
                        })
                    }
                }
                Instruction::StoreLocal { local, source } => {
                    let src = reg(*source);
                    let slot = plan.local_slots[*local];
                    ensure_layouts_compatible(src.layout_id, slot.layout_id, layouts, item.span)?;
                    let layout = layouts.get(slot.layout_id);
                    if slot.storage_kind == LocalStorageKind::Inline
                        && layout.is_bitwise_copy()
                        && slot.layout_id == src.layout_id
                        && plan.local_mutability[*local]
                        && (slot.borrow_header_index == u16::MAX || layout.borrow_nodes == 1)
                    {
                        copy_bitwise_op(slot.byte_offset, src.byte_offset, layout.size)
                    } else if slot.storage_kind == LocalStorageKind::Captured
                        && layout.is_bitwise_copy()
                        && !layout.contains_refs()
                        && layout.align <= 8
                        && layout.borrow_nodes <= 1
                        && slot.layout_id == src.layout_id
                        && matches!(layout.size, 4 | 8)
                    {
                        if layout.size == 4 {
                            VmOp::StoreCapture4 {
                                cap_off: slot.byte_offset,
                                src_off: src.byte_offset,
                                alive_bit: u32::from(slot.drop_bit_start),
                            }
                        } else {
                            VmOp::StoreCapture8 {
                                cap_off: slot.byte_offset,
                                src_off: src.byte_offset,
                                alive_bit: u32::from(slot.drop_bit_start),
                            }
                        }
                    } else {
                        push_cold(ColdOp::StoreLocal {
                            local: *local as u32,
                            src,
                        })
                    }
                }
                Instruction::BindModuleLocal { local, slot } => {
                    push_cold(ColdOp::BindModuleLocal {
                        local: *local as u32,
                        slot: *slot as u32,
                    })
                }
                Instruction::DropLocal { local } => {
                    let slot = plan.local_slots[*local];
                    if slot.drop_bit_len == 0 {
                        VmOp::Nop
                    } else if slot.storage_kind == LocalStorageKind::Inline
                        && slot.drop_bit_len == 1
                        && matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::VmRef { .. })
                    {
                        VmOp::DropVmRef {
                            ref_off: slot.byte_offset,
                            drop_bit: u32::from(slot.drop_bit_start),
                        }
                    } else if slot.storage_kind == LocalStorageKind::Inline
                        && slot.drop_bit_len == 1
                        && matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::StrRef)
                    {
                        VmOp::DropStrRef {
                            ref_off: slot.byte_offset,
                            drop_bit: u32::from(slot.drop_bit_start),
                        }
                    } else {
                        VmOp::DropLocal {
                            local: *local as u32,
                        }
                    }
                }
                Instruction::DropRegister { register } => {
                    let r = reg(*register);
                    if r.drop_bit_len == 0 {
                        VmOp::Nop
                    } else if r.drop_bit_len == 1
                        && matches!(layouts.get(r.layout_id).kind, VmLayoutKind::VmRef { .. })
                    {
                        VmOp::DropVmRef {
                            ref_off: r.byte_offset,
                            drop_bit: u32::from(r.drop_bit_start),
                        }
                    } else if r.drop_bit_len == 1
                        && matches!(layouts.get(r.layout_id).kind, VmLayoutKind::StrRef)
                    {
                        VmOp::DropStrRef {
                            ref_off: r.byte_offset,
                            drop_bit: u32::from(r.drop_bit_start),
                        }
                    } else {
                        push_cold(ColdOp::DropRegister { reg: r })
                    }
                }
                Instruction::BorrowLocal {
                    destination,
                    local,
                    mutable,
                } => {
                    let dst = reg(*destination);
                    let slot = plan.local_slots[*local];
                    ensure_ref_layout(dst.layout_id, slot.layout_id, layouts, item.span)?;
                    if slot.storage_kind == LocalStorageKind::Inline
                        && slot.borrow_header_index != u16::MAX
                        && slot.drop_bit_len <= 1
                        && dst.drop_bit_len == 1
                        && dst.drop_bit_start < 0x8000
                        && (!*mutable || plan.local_mutability[*local])
                        && let (Ok(dst_off), Ok(src_off)) = (
                            u16::try_from(dst.byte_offset),
                            u16::try_from(slot.byte_offset),
                        )
                    {
                        let local_bit = if slot.drop_bit_len == 0 {
                            u16::MAX
                        } else {
                            slot.drop_bit_start
                        };
                        let dst_bit_mut = dst.drop_bit_start | if *mutable { 0x8000 } else { 0 };
                        VmOp::BorrowLocalFast {
                            dst_off,
                            src_off,
                            hdr_idx: slot.borrow_header_index,
                            dst_bit_mut,
                            local_bit,
                        }
                    } else {
                        push_cold(ColdOp::BorrowLocal {
                            dst,
                            local: *local as u32,
                            mutable: *mutable,
                        })
                    }
                }
                Instruction::TakePlace { destination, place } => {
                    let dst = reg(*destination);
                    let (compiled, place_layout) =
                        compile_place(place, plan, layouts, module, item.span)?;
                    if let Some(place_layout) = place_layout {
                        ensure_layouts_compatible(place_layout, dst.layout_id, layouts, item.span)?;
                    }
                    if let Some(folded) =
                        try_fold_take_place(&compiled, dst, place_layout, plan, layouts)
                    {
                        folded
                    } else {
                        let place_idx = places.len() as u32;
                        let deref_folded = try_fold_deref_take_place(
                            &compiled,
                            place_idx,
                            dst,
                            place_layout,
                            plan,
                            layouts,
                        );
                        places.push(compiled);
                        if let Some(op) = deref_folded {
                            op
                        } else {
                            push_cold(ColdOp::TakePlace { dst, place_idx })
                        }
                    }
                }
                Instruction::StorePlace { place, source } => {
                    let src = reg(*source);
                    let (compiled, place_layout) =
                        compile_place(place, plan, layouts, module, item.span)?;
                    if let Some(place_layout) = place_layout {
                        ensure_layouts_compatible(src.layout_id, place_layout, layouts, item.span)?;
                    }
                    if let Some(folded) =
                        try_fold_store_place(&compiled, src, place_layout, plan, layouts)
                    {
                        folded
                    } else {
                        let place_idx = places.len() as u32;
                        let deref_folded = try_fold_deref_store_place(
                            &compiled,
                            place_idx,
                            src,
                            place_layout,
                            plan,
                            layouts,
                        );
                        places.push(compiled);
                        if let Some(op) = deref_folded {
                            op
                        } else {
                            push_cold(ColdOp::StorePlace { place_idx, src })
                        }
                    }
                }
                Instruction::BorrowPlace {
                    destination,
                    place,
                    mutable,
                } => {
                    let dst = reg(*destination);
                    let (compiled, place_layout) =
                        compile_place(place, plan, layouts, module, item.span)?;
                    if let Some(place_layout) = place_layout {
                        ensure_ref_layout(dst.layout_id, place_layout, layouts, item.span)?;
                    }
                    let place_idx = places.len() as u32;
                    places.push(compiled);
                    push_cold(ColdOp::BorrowPlace {
                        dst,
                        place_idx,
                        mutable: *mutable,
                    })
                }
                Instruction::Dereference {
                    destination,
                    source,
                } => {
                    let dst = reg(*destination);
                    let src = reg(*source);
                    let VmLayoutKind::VmRef { inner, .. } = layouts.get(src.layout_id).kind else {
                        return Err(BytecodeError::new(
                            "cannot dereference a non-reference layout",
                            item.span,
                        ));
                    };
                    ensure_layouts_compatible(inner, dst.layout_id, layouts, item.span)?;
                    push_cold(ColdOp::Deref { dst, src })
                }
                Instruction::FollowReference {
                    destination,
                    source,
                } => {
                    let dst = reg(*destination);
                    let src = reg(*source);
                    let VmLayoutKind::VmRef { inner: mid, .. } = layouts.get(src.layout_id).kind
                    else {
                        return Err(BytecodeError::new(
                            "cannot follow a non-reference layout",
                            item.span,
                        ));
                    };
                    match layouts.get(mid).kind {
                        VmLayoutKind::VmRef { inner, .. } => {
                            ensure_ref_layout(dst.layout_id, inner, layouts, item.span)?;
                        }
                        VmLayoutKind::StrRef | VmLayoutKind::SliceRef { .. } => {
                            ensure_layouts_compatible(mid, dst.layout_id, layouts, item.span)?;
                        }
                        _ => {
                            return Err(BytecodeError::new(
                                "cannot follow reference to non-reference layout",
                                item.span,
                            ));
                        }
                    }
                    push_cold(ColdOp::FollowRef { dst, src })
                }
                Instruction::StoreDereference { reference, source } => {
                    let ref_slot = reg(*reference);
                    let src = reg(*source);
                    let VmLayoutKind::VmRef { inner, .. } = layouts.get(ref_slot.layout_id).kind
                    else {
                        return Err(BytecodeError::new(
                            "assignment target is not a reference layout",
                            item.span,
                        ));
                    };
                    ensure_layouts_compatible(src.layout_id, inner, layouts, item.span)?;
                    push_cold(ColdOp::StoreDeref { ref_slot, src })
                }
                Instruction::IntoIterator {
                    destination,
                    source,
                } => push_cold(ColdOp::IntoIterator {
                    dst: reg(*destination),
                    src: reg(*source),
                }),
                Instruction::Unary {
                    destination,
                    operator,
                    operand,
                } => push_cold(ColdOp::UnaryFallback {
                    dst: reg(*destination),
                    op: *operator,
                    operand: reg(*operand),
                }),
                Instruction::NumericUnary {
                    destination,
                    operator,
                    operand,
                    kind,
                } => VmOp::NumUnary {
                    dst_off: reg(*destination).byte_offset,
                    src_off: reg(*operand).byte_offset,
                    op: *operator,
                    kind: *kind,
                },
                Instruction::Cast {
                    destination,
                    source,
                    from,
                    target,
                } => VmOp::IntCast {
                    dst_off: reg(*destination).byte_offset,
                    src_off: reg(*source).byte_offset,
                    from: *from,
                    target: *target,
                },
                Instruction::Binary {
                    destination,
                    left,
                    operator,
                    right,
                } => push_cold(ColdOp::BinaryFallback {
                    dst: reg(*destination),
                    left: reg(*left),
                    op: *operator,
                    right: reg(*right),
                }),
                Instruction::IntegerBinary {
                    destination,
                    left,
                    operator,
                    right,
                    integer,
                } => {
                    let dst_off = reg(*destination).byte_offset;
                    let left_off = reg(*left).byte_offset;
                    let right_off = reg(*right).byte_offset;
                    match (*integer, *operator) {
                        (IntegerType::I32, BinaryOp::Add) => VmOp::AddI32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (IntegerType::I32, BinaryOp::Subtract) => VmOp::SubI32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (IntegerType::I32, BinaryOp::Multiply) => VmOp::MulI32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (IntegerType::I32, BinaryOp::Remainder) => VmOp::RemI32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (IntegerType::I32, BinaryOp::Less) => VmOp::LtI32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (IntegerType::I32, BinaryOp::LessEqual) => VmOp::LeI32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (IntegerType::I32, BinaryOp::Equal) => VmOp::EqI32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (IntegerType::Usize, BinaryOp::Add) => VmOp::AddUsize {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (IntegerType::Usize, BinaryOp::Less) => VmOp::LtUsize {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        _ => VmOp::IntBin {
                            dst_off,
                            left_off,
                            right_off,
                            op: *operator,
                            kind: *integer,
                        },
                    }
                }
                Instruction::FloatBinary {
                    destination,
                    left,
                    operator,
                    right,
                    float,
                } => {
                    let dst_off = reg(*destination).byte_offset;
                    let left_off = reg(*left).byte_offset;
                    let right_off = reg(*right).byte_offset;
                    match (*float, *operator) {
                        (FloatType::F64, BinaryOp::Add) => VmOp::AddF64 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F64, BinaryOp::Subtract) => VmOp::SubF64 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F64, BinaryOp::Multiply) => VmOp::MulF64 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F64, BinaryOp::Divide) => VmOp::DivF64 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F64, BinaryOp::Less) => VmOp::LtF64 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F64, BinaryOp::LessEqual) => VmOp::LeF64 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F32, BinaryOp::Add) => VmOp::AddF32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F32, BinaryOp::Subtract) => VmOp::SubF32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F32, BinaryOp::Multiply) => VmOp::MulF32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F32, BinaryOp::Divide) => VmOp::DivF32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F32, BinaryOp::Less) => VmOp::LtF32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        (FloatType::F32, BinaryOp::LessEqual) => VmOp::LeF32 {
                            dst_off,
                            left_off,
                            right_off,
                        },
                        _ => VmOp::FloatBin {
                            dst_off,
                            left_off,
                            right_off,
                            op: *operator,
                            kind: *float,
                        },
                    }
                }
                Instruction::Call {
                    destination,
                    function: callee,
                    arguments,
                } => {
                    let dst = reg(*destination);
                    let callee_plan = &frame_plans[*callee];
                    let ret_size = layouts.get(callee_plan.return_layout).size;
                    let can_fast_call = (callee_plan.is_trivial_copy_frame
                        || callee_plan.is_fast_ref_frame)
                        && dst.drop_bit_len == 0
                        && dst.layout_id == callee_plan.return_layout
                        && ret_size <= u16::MAX as u32
                        && arguments.len() == callee_plan.parameter_count
                        && arguments.len() <= u16::MAX as usize
                        && arguments.iter().enumerate().all(|(i, &arg_r)| {
                            let arg = reg(arg_r);
                            let param = callee_plan.local_slots[i];
                            let size = layouts.get(param.layout_id).size;
                            arg.layout_id == param.layout_id
                                && arg.drop_bit_len == param.drop_bit_len
                                && arg.drop_bit_len <= 1
                                && arg.drop_bit_start < u16::MAX
                                && size <= u16::MAX as u32
                        });
                    if can_fast_call {
                        let params_start = fast_param_copies.len() as u32;
                        for (i, &arg_r) in arguments.iter().enumerate() {
                            let arg = reg(arg_r);
                            let param = callee_plan.local_slots[i];
                            let size = layouts.get(param.layout_id).size;
                            if size > 0 {
                                let clear_src_bit = if arg.drop_bit_len == 1 {
                                    arg.drop_bit_start
                                } else {
                                    u16::MAX
                                };
                                fast_param_copies.push(FastParamCopy {
                                    src_off: arg.byte_offset,
                                    dst_off: param.byte_offset,
                                    size: size as u16,
                                    clear_src_bit,
                                });
                            }
                        }
                        let param_count = (fast_param_copies.len() as u32 - params_start) as u16;
                        let call_idx = fast_calls.len() as u32;
                        fast_calls.push(CallDirectFastData {
                            dst_off: dst.byte_offset,
                            function: *callee as u32,
                            params_start,
                            param_count,
                            ret_size: ret_size as u16,
                        });
                        VmOp::CallDirectFast { call_idx }
                    } else {
                        let args_idx = push_args(arguments);
                        let call_idx = call_directs.len() as u32;
                        call_directs.push(CallDirectData {
                            dst,
                            function: *callee as u32,
                            args_idx,
                        });
                        VmOp::CallDirect { call_idx }
                    }
                }
                Instruction::CallValue {
                    destination,
                    callee,
                    arguments,
                } => {
                    let args_idx = push_args(arguments);
                    let call_idx = call_values.len() as u32;
                    call_values.push(CallValueData {
                        dst: reg(*destination),
                        callee: reg(*callee),
                        args_idx,
                        callee_local: u32::MAX,
                    });
                    VmOp::CallValue { call_idx }
                }
                Instruction::CallImport {
                    destination,
                    import,
                    arguments,
                } => {
                    let args_idx = push_args(arguments);
                    push_cold(ColdOp::CallImport {
                        dst: reg(*destination),
                        import: *import as u32,
                        args_idx,
                    })
                }
                Instruction::CallNative {
                    destination,
                    import,
                    arguments,
                } => {
                    let dst = reg(*destination);
                    let arg_slots: Vec<SlotRef> = arguments.iter().map(|&r| reg(r)).collect();
                    let args_idx = push_args(arguments);
                    let symbol = module.native_imports[*import].symbol.as_str();
                    if let Some(raw_plan) = raw_native::link_call_site(
                        symbol,
                        dst,
                        &arg_slots,
                        layouts,
                        module,
                        *import as u32,
                    ) {
                        if raw_plan.is_str_slice_len() && arg_slots.len() == 1 {
                            let src = arg_slots[0];
                            let src_bit = if src.drop_bit_len == 0 {
                                u32::MAX
                            } else {
                                u32::from(src.drop_bit_start)
                            };
                            VmOp::StrSliceLen {
                                dst_off: dst.byte_offset,
                                src_off: src.byte_offset,
                                src_bit,
                            }
                        } else if let Some((item_offset, item_size)) =
                            raw_plan.option_unwrap_or_info()
                            && arg_slots.len() == 2
                            && dst.drop_bit_len == 0
                            && arg_slots[0].drop_bit_len == 0
                            && arg_slots[1].drop_bit_len == 0
                            && matches!(item_size, 4 | 8)
                            && let (Ok(dst_off), Ok(opt_off), Ok(def_off), Ok(item_off)) = (
                                u16::try_from(dst.byte_offset),
                                u16::try_from(arg_slots[0].byte_offset),
                                u16::try_from(arg_slots[1].byte_offset),
                                u16::try_from(item_offset),
                            )
                        {
                            if item_size == 4 {
                                VmOp::OptionUnwrapOr4 {
                                    dst_off,
                                    opt_off,
                                    def_off,
                                    item_off,
                                }
                            } else {
                                VmOp::OptionUnwrapOr8 {
                                    dst_off,
                                    opt_off,
                                    def_off,
                                    item_off,
                                }
                            }
                        } else {
                            let is_leaf = raw_plan.is_non_reentrant();
                            let plan_idx = raw_natives.len() as u32;
                            raw_natives.push(raw_plan);
                            let call_idx = raw_native_calls.len() as u32;
                            raw_native_calls.push(CallNativeRawData {
                                dst,
                                plan_idx,
                                args_idx,
                                is_leaf,
                                direct_arg0: None,
                                direct_arg1: None,
                            });
                            VmOp::CallNativeRaw { call_idx }
                        }
                    } else {
                        push_cold(ColdOp::CallNative {
                            dst,
                            import: *import as u32,
                            args_idx,
                        })
                    }
                }
                Instruction::Construct {
                    destination,
                    variant,
                    fields,
                    ..
                } => {
                    let dst = reg(*destination);
                    match variant {
                        Some(v) => {
                            if let Some(fast) =
                                try_fold_construct_enum1(dst, *v, fields, &reg, layouts)
                            {
                                fast
                            } else {
                                let args_idx = push_args(fields);
                                push_cold(ColdOp::ConstructEnum {
                                    dst,
                                    variant: *v as u32,
                                    args_idx,
                                })
                            }
                        }
                        None => {
                            let args_idx = push_args(fields);
                            push_cold(ColdOp::ConstructStruct { dst, args_idx })
                        }
                    }
                }
                Instruction::BuildTuple {
                    destination,
                    elements,
                    ..
                } => {
                    let args_idx = push_args(elements);
                    push_cold(ColdOp::BuildTuple {
                        dst: reg(*destination),
                        args_idx,
                    })
                }
                Instruction::BuildArray {
                    destination,
                    elements,
                    ..
                } => {
                    let args_idx = push_args(elements);
                    push_cold(ColdOp::BuildArray {
                        dst: reg(*destination),
                        args_idx,
                    })
                }
                Instruction::BuildRepeatArray {
                    destination,
                    value,
                    count,
                    ..
                } => push_cold(ColdOp::BuildRepeatArray {
                    dst: reg(*destination),
                    val: reg(*value),
                    count_off: reg(*count).byte_offset,
                }),
                Instruction::BuildRange {
                    destination,
                    start,
                    end,
                } => push_cold(ColdOp::BuildRange {
                    dst: reg(*destination),
                    start: reg(*start),
                    end: reg(*end),
                }),
                Instruction::BuildOptionNone { destination, .. } => {
                    push_cold(ColdOp::BuildOptionNone {
                        dst: reg(*destination),
                    })
                }
                Instruction::BuildOptionSome {
                    destination,
                    source,
                    ..
                } => {
                    let dst = reg(*destination);
                    let VmLayoutKind::Option { item_offset, .. } = layouts.get(dst.layout_id).kind
                    else {
                        return Err(BytecodeError::new(
                            "BuildOptionSome destination does not have Option layout",
                            item.span,
                        ));
                    };
                    push_cold(ColdOp::BuildOptionSome {
                        dst,
                        src: reg(*source),
                        item_offset,
                    })
                }
                Instruction::BuildResultOk {
                    destination,
                    source,
                    ..
                } => {
                    let dst = reg(*destination);
                    let VmLayoutKind::Result { payload_offset, .. } =
                        layouts.get(dst.layout_id).kind
                    else {
                        return Err(BytecodeError::new(
                            "BuildResultOk destination does not have Result layout",
                            item.span,
                        ));
                    };
                    push_cold(ColdOp::BuildResultOk {
                        dst,
                        src: reg(*source),
                        payload_offset,
                    })
                }
                Instruction::BuildResultErr {
                    destination,
                    source,
                    ..
                } => {
                    let dst = reg(*destination);
                    let VmLayoutKind::Result { payload_offset, .. } =
                        layouts.get(dst.layout_id).kind
                    else {
                        return Err(BytecodeError::new(
                            "BuildResultErr destination does not have Result layout",
                            item.span,
                        ));
                    };
                    push_cold(ColdOp::BuildResultErr {
                        dst,
                        src: reg(*source),
                        payload_offset,
                    })
                }
                Instruction::TryResult {
                    destination,
                    source,
                } => push_cold(ColdOp::TryResult {
                    dst: reg(*destination),
                    src: reg(*source),
                }),
                Instruction::ReadTag {
                    destination,
                    source,
                    type_id,
                } => {
                    let dst_off = reg(*destination).byte_offset;
                    let src = reg(*source);
                    match layouts.get(src.layout_id).kind {
                        VmLayoutKind::Variant {
                            type_id: actual_tid,
                            ..
                        } if actual_tid == *type_id => VmOp::Copy4 {
                            dst_off,
                            src_off: src.byte_offset,
                        },
                        VmLayoutKind::Option { .. } => {
                            if let Some(tags) = resolve_sum_tags(module, *type_id, false) {
                                VmOp::ReadTagSum {
                                    dst_off,
                                    src_off: src.byte_offset,
                                    tags,
                                }
                            } else {
                                push_cold(ColdOp::ReadTag {
                                    dst_off,
                                    src,
                                    type_id: *type_id as u32,
                                })
                            }
                        }
                        VmLayoutKind::Result { .. } => {
                            if let Some(tags) = resolve_sum_tags(module, *type_id, true) {
                                VmOp::ReadTagSum {
                                    dst_off,
                                    src_off: src.byte_offset,
                                    tags,
                                }
                            } else {
                                push_cold(ColdOp::ReadTag {
                                    dst_off,
                                    src,
                                    type_id: *type_id as u32,
                                })
                            }
                        }
                        VmLayoutKind::VmRef { inner, .. } => {
                            let VmOp::Cold { idx: cold_idx } = push_cold(ColdOp::ReadTag {
                                dst_off,
                                src,
                                type_id: *type_id as u32,
                            }) else {
                                unreachable!()
                            };
                            if let (Ok(d16), Ok(r16), Ok(c16)) = (
                                u16::try_from(dst_off),
                                u16::try_from(src.byte_offset),
                                u16::try_from(cold_idx),
                            ) {
                                match layouts.get(inner).kind {
                                    VmLayoutKind::Variant {
                                        type_id: actual_tid,
                                        ..
                                    } if actual_tid == *type_id => VmOp::ReadTagRefU32 {
                                        dst_off: d16,
                                        ref_off: r16,
                                        cold_idx: c16,
                                    },
                                    VmLayoutKind::Option { .. } => {
                                        if let Some(tags) =
                                            resolve_sum_tags(module, *type_id, false)
                                        {
                                            VmOp::ReadTagRefSum {
                                                dst_off: d16,
                                                ref_off: r16,
                                                tags,
                                                cold_idx: c16,
                                            }
                                        } else {
                                            VmOp::Cold { idx: cold_idx }
                                        }
                                    }
                                    VmLayoutKind::Result { .. } => {
                                        if let Some(tags) = resolve_sum_tags(module, *type_id, true)
                                        {
                                            VmOp::ReadTagRefSum {
                                                dst_off: d16,
                                                ref_off: r16,
                                                tags,
                                                cold_idx: c16,
                                            }
                                        } else {
                                            VmOp::Cold { idx: cold_idx }
                                        }
                                    }
                                    _ => VmOp::Cold { idx: cold_idx },
                                }
                            } else {
                                VmOp::Cold { idx: cold_idx }
                            }
                        }
                        _ => push_cold(ColdOp::ReadTag {
                            dst_off,
                            src,
                            type_id: *type_id as u32,
                        }),
                    }
                }
                Instruction::ProjectField {
                    destination,
                    source,
                    type_id,
                    variant,
                    field,
                    access,
                } => {
                    let dst = reg(*destination);
                    let src = reg(*source);
                    let VmOp::Cold { idx: cold_idx } = push_cold(ColdOp::ProjectField {
                        dst,
                        src,
                        type_id: *type_id as u32,
                        variant: variant.map_or(u32::MAX, |v| v as u32),
                        field: *field as u32,
                        access: *access,
                    }) else {
                        unreachable!()
                    };
                    if let VmLayoutKind::VmRef { inner, .. } = layouts.get(src.layout_id).kind
                        && dst.drop_bit_len == 1
                        && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::VmRef { .. })
                        && let Some((byte_off, hdr_delta)) =
                            resolve_projection_offset_static(layouts, inner, *variant, *field)
                        && hdr_delta < 0x8000
                        && let (Ok(d16), Ok(s16), Ok(b16), Ok(c16)) = (
                            u16::try_from(dst.byte_offset),
                            u16::try_from(src.byte_offset),
                            u16::try_from(byte_off),
                            u16::try_from(cold_idx),
                        )
                    {
                        let mutable = matches!(access, MirFieldAccess::BorrowMut);
                        let hdr_delta_mut = hdr_delta | if mutable { 0x8000 } else { 0 };
                        VmOp::ProjectRefField {
                            dst_off: d16,
                            src_off: s16,
                            byte_off: b16,
                            hdr_delta_mut,
                            dst_bit: dst.drop_bit_start,
                            cold_idx: c16,
                        }
                    } else {
                        VmOp::Cold { idx: cold_idx }
                    }
                }
                Instruction::ProjectElement {
                    destination,
                    source,
                    index,
                    access,
                } => {
                    let dst = reg(*destination);
                    let src = reg(*source);
                    let VmOp::Cold { idx: cold_idx } = push_cold(ColdOp::ProjectElement {
                        dst,
                        src,
                        index: *index as u32,
                        access: *access,
                    }) else {
                        unreachable!()
                    };
                    if let VmLayoutKind::VmRef { inner, .. } = layouts.get(src.layout_id).kind
                        && dst.drop_bit_len == 1
                        && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::VmRef { .. })
                        && let Some((byte_off, hdr_delta)) =
                            resolve_projection_offset_static(layouts, inner, None, *index)
                        && hdr_delta < 0x8000
                        && let (Ok(d16), Ok(s16), Ok(b16), Ok(c16)) = (
                            u16::try_from(dst.byte_offset),
                            u16::try_from(src.byte_offset),
                            u16::try_from(byte_off),
                            u16::try_from(cold_idx),
                        )
                    {
                        let mutable = matches!(access, MirFieldAccess::BorrowMut);
                        let hdr_delta_mut = hdr_delta | if mutable { 0x8000 } else { 0 };
                        VmOp::ProjectRefField {
                            dst_off: d16,
                            src_off: s16,
                            byte_off: b16,
                            hdr_delta_mut,
                            dst_bit: dst.drop_bit_start,
                            cold_idx: c16,
                        }
                    } else {
                        VmOp::Cold { idx: cold_idx }
                    }
                }
                Instruction::Jump { target } => VmOp::Jump {
                    target: *target as u32,
                },
                Instruction::Branch {
                    condition,
                    then_target,
                    else_target,
                } => VmOp::Branch {
                    cond_off: reg(*condition).byte_offset,
                    then_target: *then_target as u32,
                    else_target: *else_target as u32,
                },
                Instruction::SwitchTag {
                    tag,
                    targets,
                    default,
                } => {
                    let table_idx = switch_tables.len() as u32;
                    let default_u32 = *default as u32;
                    let table = if !targets.is_empty()
                        && targets
                            .iter()
                            .all(|&(k, _)| k <= SwitchTable::MAX_DENSE_KEY)
                    {
                        let max_k = targets.iter().map(|&(k, _)| k as usize).max().unwrap_or(0);
                        let mut dense = vec![default_u32; max_k + 1];
                        for &(k, t) in targets.iter().rev() {
                            dense[k as usize] = t as u32;
                        }
                        SwitchTable::Dense(dense.into_boxed_slice())
                    } else {
                        SwitchTable::Sparse(
                            targets
                                .iter()
                                .map(|&(k, t)| (k, t as u32))
                                .collect::<Vec<_>>()
                                .into_boxed_slice(),
                        )
                    };
                    switch_tables.push(table);
                    VmOp::SwitchTag {
                        tag_off: reg(*tag).byte_offset,
                        table_idx,
                        default: default_u32,
                    }
                }
                Instruction::IteratorNext {
                    iterator,
                    destination,
                    some_target,
                    none_target,
                } => {
                    let iter = reg(*iterator);
                    let is_cursor = matches!(
                        layouts.get(iter.layout_id).kind,
                        VmLayoutKind::VmCursor { .. }
                    );
                    let data_idx = iter_nexts.len() as u32;
                    iter_nexts.push(IterNextData {
                        iter,
                        dst: reg(*destination),
                        is_cursor,
                    });
                    VmOp::IteratorNext {
                        data_idx,
                        some_target: *some_target as u32,
                        none_target: *none_target as u32,
                    }
                }
                Instruction::Return { source } => {
                    let src = reg(*source);
                    if plan.is_trivial_copy_frame
                        && src.drop_bit_len == 0
                        && src.layout_id == plan.return_layout
                    {
                        match layouts.get(src.layout_id).size {
                            0 => VmOp::ReturnUnit,
                            4 => VmOp::ReturnCopy4 {
                                src_off: src.byte_offset,
                            },
                            8 => VmOp::ReturnCopy8 {
                                src_off: src.byte_offset,
                            },
                            _ => {
                                let slot_idx = return_slots.len() as u32;
                                return_slots.push(src);
                                VmOp::Return { slot_idx }
                            }
                        }
                    } else if (plan.is_fast_closure_frame || plan.is_fast_ref_frame)
                        && src.drop_bit_len == 0
                        && src.layout_id == plan.return_layout
                    {
                        match layouts.get(src.layout_id).size {
                            0 => VmOp::ReturnFastDropUnit,
                            4 => VmOp::ReturnFastDrop4 {
                                src_off: src.byte_offset,
                            },
                            8 => VmOp::ReturnFastDrop8 {
                                src_off: src.byte_offset,
                            },
                            _ => {
                                let slot_idx = return_slots.len() as u32;
                                return_slots.push(src);
                                VmOp::Return { slot_idx }
                            }
                        }
                    } else {
                        let slot_idx = return_slots.len() as u32;
                        return_slots.push(src);
                        VmOp::Return { slot_idx }
                    }
                }
                Instruction::MatchFail => VmOp::MatchFail,
            };
            ops.push(op);
        }

        let straight_line_steps = optimize::optimize_and_finalize(
            function,
            plan,
            layouts,
            &mut ops,
            &mut spans,
            &cold_ops,
            &mut call_directs,
            &mut call_values,
            &mut fast_calls,
            &mut fast_param_copies,
            &mut raw_native_calls,
            &raw_natives,
            &iter_nexts,
            &mut return_slots,
            &mut arg_lists,
            &mut switch_tables,
            &mut places,
        )?;

        Ok(Self {
            ops: ops.into_boxed_slice(),
            spans: spans.into_boxed_slice(),
            straight_line_steps,
            cold_ops: cold_ops.into_boxed_slice(),
            call_directs: call_directs.into_boxed_slice(),
            call_values: call_values.into_boxed_slice(),
            fast_calls: fast_calls.into_boxed_slice(),
            fast_param_copies: fast_param_copies.into_boxed_slice(),
            raw_native_calls: raw_native_calls.into_boxed_slice(),
            iter_nexts: iter_nexts.into_boxed_slice(),
            return_slots: return_slots.into_boxed_slice(),
            strings: strings.into_boxed_slice(),
            i128_consts: i128_consts.into_boxed_slice(),
            arg_lists: arg_lists.into_boxed_slice(),
            capture_lists: capture_lists.into_boxed_slice(),
            switch_tables: switch_tables.into_boxed_slice(),
            places: places.into_boxed_slice(),
            raw_natives: raw_natives.into_boxed_slice(),
        })
    }
}

/// Resolves `Option` (`None`/`Some`) or `Result` (`Err`/`Ok`) variant discriminants once at link time.
/// Encoded as `bits 0..15 = false_tag (None/Err)`, `bit 15 = is_result`, `bits 16..32 = true_tag (Some/Ok)`.
fn resolve_sum_tags(module: &BytecodeModule, type_id: usize, is_result: bool) -> Option<u32> {
    let Some(RuntimeType::Enum(decl)) = module.types.get(type_id) else {
        return None;
    };
    let (false_tag, true_tag) = if let Some(builtin) =
        rils_frontend::standard_library::BuiltinEnumDeclaration::named(&decl.name)
    {
        let (true_branch, false_branch) = if is_result {
            (rils_builtins::SumBranch::Ok, rils_builtins::SumBranch::Err)
        } else {
            (
                rils_builtins::SumBranch::Some,
                rils_builtins::SumBranch::None,
            )
        };
        let find = |branch| {
            (0..builtin.variants.len())
                .find(|&idx| builtin.native_branch(idx) == Some(branch))
                .and_then(|idx| u16::try_from(idx).ok())
        };
        (find(false_branch)?, find(true_branch)?)
    } else if is_result {
        (1u16, 0u16)
    } else {
        (0u16, 1u16)
    };
    if false_tag >= 0x8000 {
        return None;
    }
    let lo = u32::from(false_tag) | if is_result { 0x8000 } else { 0 };
    Some(lo | (u32::from(true_tag) << 16))
}

/// Link-time equivalent of `VirtualMachine::resolve_projection_offset`.
fn resolve_projection_offset_static(
    layouts: &LayoutTable,
    owner_layout_id: rils_native::LayoutId,
    variant: Option<usize>,
    field_idx: usize,
) -> Option<(u32, u16)> {
    match &layouts.get(owner_layout_id).kind {
        VmLayoutKind::Record { fields, .. } | VmLayoutKind::Tuple { fields, .. } => {
            let f = fields.get(field_idx)?;
            Some((f.offset, f.borrow_node_offset))
        }
        VmLayoutKind::Array {
            item,
            length,
            stride,
            per_elem_borrow,
        } => {
            if field_idx >= *length {
                return None;
            }
            let byte_offset = u32::try_from(field_idx).ok()?.checked_mul(*stride)?;
            let header_delta = if *per_elem_borrow {
                let item_nodes = layouts.get(*item).borrow_nodes;
                1u16.checked_add(u16::try_from(field_idx).ok()?.checked_mul(item_nodes)?)?
            } else {
                0
            };
            Some((byte_offset, header_delta))
        }
        VmLayoutKind::Option { item_offset, .. } if field_idx == 0 => Some((*item_offset, 1)),
        VmLayoutKind::Result { payload_offset, .. } if field_idx == 0 => Some((*payload_offset, 1)),
        VmLayoutKind::Variant {
            payload_offset,
            variants,
            ..
        } => {
            let case = variants.get(variant?)?;
            let field_off = match &layouts.get(case.payload_layout).kind {
                VmLayoutKind::Tuple { fields, .. } => fields.get(field_idx)?.offset,
                _ if field_idx == 0 => 0,
                _ => return None,
            };
            Some((*payload_offset + field_off, 1))
        }
        _ => None,
    }
}

/// Folds 0- or 1-field `VmLayoutKind::Variant` construction into compact [`VmOp::ConstructEnum1`].
fn try_fold_construct_enum1(
    dst: SlotRef,
    variant: usize,
    fields: &[usize],
    reg: &impl Fn(usize) -> SlotRef,
    layouts: &LayoutTable,
) -> Option<VmOp> {
    if fields.len() > 1 || variant > u8::MAX as usize {
        return None;
    }
    let VmLayoutKind::Variant {
        payload_offset,
        variants,
        ..
    } = &layouts.get(dst.layout_id).kind
    else {
        return None;
    };
    let case = variants.get(variant)?;
    if *payload_offset > u8::MAX as u32 {
        return None;
    }
    let dst_off = u16::try_from(dst.byte_offset).ok()?;
    let variant_and_payoff = (variant as u16) | ((*payload_offset as u16) << 8);
    if fields.is_empty() {
        if !matches!(layouts.get(case.payload_layout).kind, VmLayoutKind::Unit) {
            return None;
        }
        return Some(VmOp::ConstructEnum1 {
            dst_off,
            src_off: 0,
            variant_and_payoff,
            dst_drop_start: dst.drop_bit_start,
            src_bit_and_size: 0x0FFF,
            dst_drop_len: dst.drop_bit_len,
        });
    }
    let arg = reg(fields[0]);
    if arg.drop_bit_len > 1 {
        return None;
    }
    // Single-field tuple or direct payload: verify payload field offset == 0 and exact size.
    let expected_layout = match &layouts.get(case.payload_layout).kind {
        VmLayoutKind::Tuple { fields: tf, .. } if tf.len() == 1 && tf[0].offset == 0 => {
            tf[0].layout_id
        }
        VmLayoutKind::Tuple { .. } | VmLayoutKind::Unit => return None,
        _ => case.payload_layout,
    };
    if arg.layout_id != expected_layout {
        return None;
    }
    let size = layouts.get(arg.layout_id).size;
    let size_code: u16 = match size {
        0 => 0,
        4 => 4,
        8 => 8,
        _ => return None,
    };
    let src_off = u16::try_from(arg.byte_offset).ok()?;
    let src_bit: u16 = if arg.drop_bit_len == 0 {
        0x0FFF
    } else if arg.drop_bit_start < 0x0FFF {
        arg.drop_bit_start
    } else {
        return None;
    };
    Some(VmOp::ConstructEnum1 {
        dst_off,
        src_off,
        variant_and_payoff,
        dst_drop_start: dst.drop_bit_start,
        src_bit_and_size: src_bit | (size_code << 12),
        dst_drop_len: dst.drop_bit_len,
    })
}
