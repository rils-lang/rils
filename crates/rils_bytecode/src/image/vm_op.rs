//! Link-time compilation of verified `.rilbc` v9 functions into flat offset-addressed `VmOp`s.

use rils_native::LayoutId;

use crate::{
    ast::{BinaryOp, UnaryOp},
    mir::{MirFieldAccess, MirNumericUnaryKind},
    source::Span,
    types::{FloatType, IntegerType},
};

use super::{
    BytecodeError, BytecodeFunction, BytecodePlace, BytecodeProjection, Constant, FramePlan,
    Instruction, LayoutTable, LocalStorageKind, SlotPlan, VmLayoutKind,
};

/// Compact descriptor for a register or local slot inside the active linear stack frame.
#[derive(Clone, Copy, Debug)]
pub(in crate::image) struct SlotRef {
    pub(in crate::image) byte_offset: u32,
    pub(in crate::image) layout_id: LayoutId,
    pub(in crate::image) drop_bit_start: u16,
    pub(in crate::image) drop_bit_len: u16,
}

impl SlotRef {
    #[inline]
    pub(in crate::image) fn from_plan(plan: SlotPlan) -> Self {
        Self {
            byte_offset: plan.byte_offset,
            layout_id: plan.layout_id,
            drop_bit_start: plan.drop_bit_start,
            drop_bit_len: plan.drop_bit_len,
        }
    }
}

/// Pre-resolved projection step inside a [`CompiledPlace`].
#[derive(Clone, Debug)]
pub(in crate::image) enum CompiledPlaceStep {
    /// Dereference a `VmRef` stored at the current place to reach its referent.
    DerefRef { inner_layout: LayoutId },
    /// Static byte-offset projection into an inline `Record` or `Tuple`.
    Field {
        field_index: u32,
        offset: u32,
        layout_id: LayoutId,
        drop_bit_offset: u16,
        borrow_node_delta: u16,
        parent_has_header_bit: bool,
    },
    /// Checked element projection into a fixed-length inline `[T; N]`.
    ArrayIndex {
        index_off: u32,
        item_layout: LayoutId,
        length: usize,
        stride: u32,
        per_elem_drop: bool,
        elem_borrow_nodes: u16,
        per_elem_borrow: bool,
    },
    /// Checked element projection into a 24-byte `VmSliceRef` (`&[T]` / `&mut [T]`).
    SliceIndex {
        index_off: u32,
        item_layout: LayoutId,
        stride: u32,
    },
    /// Dynamic sequence/slice indexing (`Vec<T>` / dynamic sequence).
    DynamicIndex { index_off: u32 },
    /// Fallback dynamic named field lookup (only for opaque/dynamic receivers).
    DynamicField { name: String },
}

/// Pre-resolved storage place chain for `TakePlace` / `StorePlace` / `BorrowPlace`.
#[derive(Clone, Debug)]
pub(in crate::image) struct CompiledPlace {
    pub(in crate::image) local: u32,
    pub(in crate::image) steps: Box<[CompiledPlaceStep]>,
}

/// Flat, pre-bound linear-stack VM instruction compiled once per function at link time.
#[derive(Clone, Copy, Debug)]
pub(in crate::image) enum VmOp {
    Nop,
    LoadImm8 {
        dst_off: u32,
        val: u8,
    },
    LoadImm16 {
        dst_off: u32,
        val: u16,
    },
    LoadImm32 {
        dst_off: u32,
        val: u32,
    },
    LoadImm64 {
        dst_off: u32,
        val: u64,
    },
    LoadImm128 {
        dst_off: u32,
        idx: u32,
    },
    LoadString {
        dst: SlotRef,
        str_idx: u32,
    },
    LoadStrLit {
        dst: SlotRef,
        str_idx: u32,
    },
    Copy4 {
        dst_off: u32,
        src_off: u32,
    },
    Copy8 {
        dst_off: u32,
        src_off: u32,
    },
    CopyBitwise {
        dst_off: u32,
        src_off: u32,
        size: u32,
    },
    AddI32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    SubI32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    MulI32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    RemI32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    LtI32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    LeI32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    IntBin {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
        op: BinaryOp,
        kind: IntegerType,
    },
    FloatBin {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
        op: BinaryOp,
        kind: FloatType,
    },
    NumUnary {
        dst_off: u32,
        src_off: u32,
        op: UnaryOp,
        kind: MirNumericUnaryKind,
    },
    IntCast {
        dst_off: u32,
        src_off: u32,
        from: IntegerType,
        target: IntegerType,
    },
    InitLocal {
        local: u32,
        src: SlotRef,
        module_slot: u32,
    },
    StoreLocal {
        local: u32,
        src: SlotRef,
    },
    TakeLocal {
        dst: SlotRef,
        local: u32,
    },
    BindModuleLocal {
        local: u32,
        slot: u32,
    },
    DropLocal {
        local: u32,
    },
    DropRegister {
        reg: SlotRef,
    },
    BorrowLocal {
        dst: SlotRef,
        local: u32,
        mutable: bool,
    },
    BorrowTemp {
        dst: SlotRef,
        src: SlotRef,
        temp_slot: u32,
        mutable: bool,
    },
    Reborrow {
        dst: SlotRef,
        src: SlotRef,
        mutable: bool,
    },
    CoerceStr {
        dst: SlotRef,
        src: SlotRef,
    },
    CoerceSlice {
        dst: SlotRef,
        src: SlotRef,
        mutable: bool,
    },
    FollowRef {
        dst: SlotRef,
        src: SlotRef,
    },
    Deref {
        dst: SlotRef,
        src: SlotRef,
    },
    StoreDeref {
        ref_slot: SlotRef,
        src: SlotRef,
    },
    TakePlace {
        dst: SlotRef,
        place_idx: u32,
    },
    StorePlace {
        place_idx: u32,
        src: SlotRef,
    },
    BorrowPlace {
        dst: SlotRef,
        place_idx: u32,
        mutable: bool,
    },
    ConstructStruct {
        dst: SlotRef,
        args_idx: u32,
    },
    ConstructEnum {
        dst: SlotRef,
        variant: u32,
        args_idx: u32,
    },
    BuildTuple {
        dst: SlotRef,
        args_idx: u32,
    },
    BuildArray {
        dst: SlotRef,
        args_idx: u32,
    },
    BuildRepeatArray {
        dst: SlotRef,
        val: SlotRef,
        count_off: u32,
    },
    BuildRange {
        dst: SlotRef,
        start: SlotRef,
        end: SlotRef,
    },
    BuildOptionNone {
        dst: SlotRef,
    },
    BuildOptionSome {
        dst: SlotRef,
        src: SlotRef,
        item_offset: u32,
    },
    BuildResultOk {
        dst: SlotRef,
        src: SlotRef,
        payload_offset: u32,
    },
    BuildResultErr {
        dst: SlotRef,
        src: SlotRef,
        payload_offset: u32,
    },
    TryResult {
        dst: SlotRef,
        src: SlotRef,
    },
    ReadTag {
        dst_off: u32,
        src: SlotRef,
        type_id: u32,
    },
    ProjectField {
        dst: SlotRef,
        src: SlotRef,
        type_id: u32,
        variant: u32,
        field: u32,
        access: MirFieldAccess,
    },
    Jump {
        target: u32,
    },
    Branch {
        cond_off: u32,
        then_target: u32,
        else_target: u32,
    },
    SwitchTag {
        tag_off: u32,
        table_idx: u32,
        default: u32,
    },
    CallDirect {
        dst: SlotRef,
        function: u32,
        args_idx: u32,
    },
    LoadFunction {
        dst: SlotRef,
        function: u32,
    },
    BindMethod {
        dst: SlotRef,
        function: u32,
        receiver: SlotRef,
    },
    CreateClosure {
        dst: SlotRef,
        function: u32,
        captures_idx: u32,
    },
    CallValue {
        dst: SlotRef,
        callee: SlotRef,
        args_idx: u32,
    },
    CallNative {
        dst: SlotRef,
        import: u32,
        args_idx: u32,
    },
    CallNativeRaw {
        dst: SlotRef,
        plan_idx: u32,
        args_idx: u32,
    },
    CallImport {
        dst: SlotRef,
        import: u32,
        args_idx: u32,
    },
    UnaryFallback {
        dst: SlotRef,
        op: UnaryOp,
        operand: SlotRef,
    },
    BinaryFallback {
        dst: SlotRef,
        left: SlotRef,
        op: BinaryOp,
        right: SlotRef,
    },
    IntoIterator {
        dst: SlotRef,
        src: SlotRef,
    },
    IteratorNext {
        iter: SlotRef,
        dst: SlotRef,
        some_target: u32,
        none_target: u32,
    },
    Return {
        src: SlotRef,
    },
    MatchFail,
}

pub(in crate::image) type SwitchTable = Box<[(u32, u32)]>;

/// Immutable compiled function body paired 1-to-1 with a [`FramePlan`].
pub(in crate::image) struct CompiledFunction {
    pub(in crate::image) ops: Box<[VmOp]>,
    pub(in crate::image) spans: Box<[Span]>,
    pub(in crate::image) strings: Box<[String]>,
    pub(in crate::image) i128_consts: Box<[i128]>,
    pub(in crate::image) arg_lists: Box<[Box<[SlotRef]>]>,
    pub(in crate::image) capture_lists: Box<[Box<[u32]>]>,
    pub(in crate::image) switch_tables: Box<[SwitchTable]>,
    pub(in crate::image) places: Box<[CompiledPlace]>,
    pub(in crate::image) raw_natives: Box<[super::raw_native::RawNativePlan]>,
}

impl CompiledFunction {
    pub(in crate::image) fn compile(
        module: &super::BytecodeModule,
        function: &BytecodeFunction,
        plan: &FramePlan,
        layouts: &LayoutTable,
    ) -> Result<Self, BytecodeError> {
        let mut ops = Vec::with_capacity(function.instructions.len());
        let mut spans = Vec::with_capacity(function.instructions.len());
        let mut strings: Vec<String> = Vec::new();
        let mut i128_consts: Vec<i128> = Vec::new();
        let mut arg_lists: Vec<Box<[SlotRef]>> = Vec::new();
        let mut capture_lists: Vec<Box<[u32]>> = Vec::new();
        let mut switch_tables: Vec<Box<[(u32, u32)]>> = Vec::new();
        let mut places: Vec<CompiledPlace> = Vec::new();
        let mut raw_natives: Vec<super::raw_native::RawNativePlan> = Vec::new();
        let mut next_temp_slot: u32 = 0;

        let reg = |index: usize| SlotRef::from_plan(plan.register_slots[index]);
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
                                VmOp::LoadStrLit { dst, str_idx }
                            } else {
                                VmOp::LoadString { dst, str_idx }
                            }
                        }
                    }
                }
                Instruction::LoadFunction {
                    destination,
                    function: callee,
                } => VmOp::LoadFunction {
                    dst: reg(*destination),
                    function: *callee as u32,
                },
                Instruction::BindMethod {
                    destination,
                    function: callee,
                    receiver,
                } => VmOp::BindMethod {
                    dst: reg(*destination),
                    function: *callee as u32,
                    receiver: reg(*receiver),
                },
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
                    VmOp::BorrowTemp {
                        dst,
                        src,
                        temp_slot,
                        mutable: *mutable,
                    }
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
                            VmLayoutKind::VmRef {
                                inner: dst_inner, ..
                            },
                            VmLayoutKind::VmRef {
                                inner: src_inner, ..
                            },
                        ) => {
                            ensure_layouts_compatible(*src_inner, *dst_inner, layouts, item.span)?;
                        }
                        _ => {
                            return Err(BytecodeError::new(
                                "reborrow requires compatible reference operand and destination layouts",
                                item.span,
                            ));
                        }
                    }
                    VmOp::Reborrow {
                        dst,
                        src,
                        mutable: *mutable,
                    }
                }
                Instruction::CoerceStr {
                    destination,
                    source,
                } => VmOp::CoerceStr {
                    dst: reg(*destination),
                    src: reg(*source),
                },
                Instruction::CoerceSlice {
                    destination,
                    source,
                    mutable,
                } => VmOp::CoerceSlice {
                    dst: reg(*destination),
                    src: reg(*source),
                    mutable: *mutable,
                },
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
                    VmOp::CreateClosure {
                        dst: reg(*destination),
                        function: *callee as u32,
                        captures_idx,
                    }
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
                    } else {
                        VmOp::TakeLocal {
                            dst,
                            local: *local as u32,
                        }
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
                    } else {
                        VmOp::InitLocal {
                            local: *local as u32,
                            src,
                            module_slot: module_slot.map_or(u32::MAX, |s| s as u32),
                        }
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
                    } else {
                        VmOp::StoreLocal {
                            local: *local as u32,
                            src,
                        }
                    }
                }
                Instruction::BindModuleLocal { local, slot } => VmOp::BindModuleLocal {
                    local: *local as u32,
                    slot: *slot as u32,
                },
                Instruction::DropLocal { local } => {
                    let slot = plan.local_slots[*local];
                    if slot.drop_bit_len == 0 {
                        VmOp::Nop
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
                    } else {
                        VmOp::DropRegister { reg: r }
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
                    VmOp::BorrowLocal {
                        dst,
                        local: *local as u32,
                        mutable: *mutable,
                    }
                }
                Instruction::TakePlace { destination, place } => {
                    let dst = reg(*destination);
                    let (compiled, place_layout) = compile_place(place, plan, layouts, item.span)?;
                    if let Some(place_layout) = place_layout {
                        ensure_layouts_compatible(place_layout, dst.layout_id, layouts, item.span)?;
                    }
                    let place_idx = places.len() as u32;
                    places.push(compiled);
                    VmOp::TakePlace { dst, place_idx }
                }
                Instruction::StorePlace { place, source } => {
                    let src = reg(*source);
                    let (compiled, place_layout) = compile_place(place, plan, layouts, item.span)?;
                    if let Some(place_layout) = place_layout {
                        ensure_layouts_compatible(src.layout_id, place_layout, layouts, item.span)?;
                    }
                    let place_idx = places.len() as u32;
                    places.push(compiled);
                    VmOp::StorePlace { place_idx, src }
                }
                Instruction::BorrowPlace {
                    destination,
                    place,
                    mutable,
                } => {
                    let dst = reg(*destination);
                    let (compiled, place_layout) = compile_place(place, plan, layouts, item.span)?;
                    if let Some(place_layout) = place_layout {
                        ensure_ref_layout(dst.layout_id, place_layout, layouts, item.span)?;
                    }
                    let place_idx = places.len() as u32;
                    places.push(compiled);
                    VmOp::BorrowPlace {
                        dst,
                        place_idx,
                        mutable: *mutable,
                    }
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
                    VmOp::Deref { dst, src }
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
                    VmOp::FollowRef { dst, src }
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
                    VmOp::StoreDeref { ref_slot, src }
                }
                Instruction::IntoIterator {
                    destination,
                    source,
                } => VmOp::IntoIterator {
                    dst: reg(*destination),
                    src: reg(*source),
                },
                Instruction::Unary {
                    destination,
                    operator,
                    operand,
                } => VmOp::UnaryFallback {
                    dst: reg(*destination),
                    op: *operator,
                    operand: reg(*operand),
                },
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
                } => VmOp::BinaryFallback {
                    dst: reg(*destination),
                    left: reg(*left),
                    op: *operator,
                    right: reg(*right),
                },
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
                } => VmOp::FloatBin {
                    dst_off: reg(*destination).byte_offset,
                    left_off: reg(*left).byte_offset,
                    right_off: reg(*right).byte_offset,
                    op: *operator,
                    kind: *float,
                },
                Instruction::Call {
                    destination,
                    function: callee,
                    arguments,
                } => {
                    let args_idx = push_args(arguments);
                    VmOp::CallDirect {
                        dst: reg(*destination),
                        function: *callee as u32,
                        args_idx,
                    }
                }
                Instruction::CallValue {
                    destination,
                    callee,
                    arguments,
                } => {
                    let args_idx = push_args(arguments);
                    VmOp::CallValue {
                        dst: reg(*destination),
                        callee: reg(*callee),
                        args_idx,
                    }
                }
                Instruction::CallImport {
                    destination,
                    import,
                    arguments,
                } => {
                    let args_idx = push_args(arguments);
                    VmOp::CallImport {
                        dst: reg(*destination),
                        import: *import as u32,
                        args_idx,
                    }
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
                    if let Some(raw_plan) = super::raw_native::link_call_site(
                        symbol,
                        dst,
                        &arg_slots,
                        layouts,
                        module,
                        *import as u32,
                    ) {
                        let plan_idx = raw_natives.len() as u32;
                        raw_natives.push(raw_plan);
                        VmOp::CallNativeRaw {
                            dst,
                            plan_idx,
                            args_idx,
                        }
                    } else {
                        VmOp::CallNative {
                            dst,
                            import: *import as u32,
                            args_idx,
                        }
                    }
                }
                Instruction::Construct {
                    destination,
                    variant,
                    fields,
                    ..
                } => {
                    let dst = reg(*destination);
                    let args_idx = push_args(fields);
                    match variant {
                        Some(v) => VmOp::ConstructEnum {
                            dst,
                            variant: *v as u32,
                            args_idx,
                        },
                        None => VmOp::ConstructStruct { dst, args_idx },
                    }
                }
                Instruction::BuildTuple {
                    destination,
                    elements,
                    ..
                } => {
                    let args_idx = push_args(elements);
                    VmOp::BuildTuple {
                        dst: reg(*destination),
                        args_idx,
                    }
                }
                Instruction::BuildArray {
                    destination,
                    elements,
                    ..
                } => {
                    let args_idx = push_args(elements);
                    VmOp::BuildArray {
                        dst: reg(*destination),
                        args_idx,
                    }
                }
                Instruction::BuildRepeatArray {
                    destination,
                    value,
                    count,
                    ..
                } => VmOp::BuildRepeatArray {
                    dst: reg(*destination),
                    val: reg(*value),
                    count_off: reg(*count).byte_offset,
                },
                Instruction::BuildRange {
                    destination,
                    start,
                    end,
                } => VmOp::BuildRange {
                    dst: reg(*destination),
                    start: reg(*start),
                    end: reg(*end),
                },
                Instruction::BuildOptionNone { destination, .. } => VmOp::BuildOptionNone {
                    dst: reg(*destination),
                },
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
                    VmOp::BuildOptionSome {
                        dst,
                        src: reg(*source),
                        item_offset,
                    }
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
                    VmOp::BuildResultOk {
                        dst,
                        src: reg(*source),
                        payload_offset,
                    }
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
                    VmOp::BuildResultErr {
                        dst,
                        src: reg(*source),
                        payload_offset,
                    }
                }
                Instruction::TryResult {
                    destination,
                    source,
                } => VmOp::TryResult {
                    dst: reg(*destination),
                    src: reg(*source),
                },
                Instruction::ReadTag {
                    destination,
                    source,
                    type_id,
                } => VmOp::ReadTag {
                    dst_off: reg(*destination).byte_offset,
                    src: reg(*source),
                    type_id: *type_id as u32,
                },
                Instruction::ProjectField {
                    destination,
                    source,
                    type_id,
                    variant,
                    field,
                    access,
                } => VmOp::ProjectField {
                    dst: reg(*destination),
                    src: reg(*source),
                    type_id: *type_id as u32,
                    variant: variant.map_or(u32::MAX, |v| v as u32),
                    field: *field as u32,
                    access: *access,
                },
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
                    switch_tables.push(
                        targets
                            .iter()
                            .map(|&(k, t)| (k, t as u32))
                            .collect::<Vec<_>>()
                            .into_boxed_slice(),
                    );
                    VmOp::SwitchTag {
                        tag_off: reg(*tag).byte_offset,
                        table_idx,
                        default: *default as u32,
                    }
                }
                Instruction::IteratorNext {
                    iterator,
                    destination,
                    some_target,
                    none_target,
                } => VmOp::IteratorNext {
                    iter: reg(*iterator),
                    dst: reg(*destination),
                    some_target: *some_target as u32,
                    none_target: *none_target as u32,
                },
                Instruction::Return { source } => VmOp::Return { src: reg(*source) },
                Instruction::MatchFail => VmOp::MatchFail,
            };
            ops.push(op);
        }

        Ok(Self {
            ops: ops.into_boxed_slice(),
            spans: spans.into_boxed_slice(),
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

fn ensure_layouts_compatible(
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

fn ensure_ref_layout(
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

fn compile_place(
    place: &BytecodePlace,
    plan: &FramePlan,
    layouts: &LayoutTable,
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
fn copy_bitwise_op(dst_off: u32, src_off: u32, size: u32) -> VmOp {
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
