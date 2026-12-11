//! Link-time compilation and optimization of verified `.rilsbc` v9 functions into compact 16-byte `VmOp`s.

use rils_native::LayoutId;

use crate::{
    ast::{BinaryOp, UnaryOp},
    mir::{MirFieldAccess, MirNumericUnaryKind},
    source::Span,
    types::{FloatType, IntegerType},
};

use super::{
    SlotPlan,
    containers::key_ops::{EqDispatch, HashDispatch, OrdDispatch},
};

mod compile;
mod direct_borrows;
mod finalize;
mod optimize;
mod peephole;
mod places;
#[cfg(test)]
mod tests;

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

/// Pre-resolved key lookup strategy for [`CompiledPlaceStep::MapIndex`].
#[derive(Clone)]
pub(in crate::image) enum MapIndexKind {
    HashMap { hash: HashDispatch, eq: EqDispatch },
    BTreeMap { ord: OrdDispatch },
}

impl std::fmt::Debug for MapIndexKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HashMap { .. } => f.write_str("HashMap"),
            Self::BTreeMap { .. } => f.write_str("BTreeMap"),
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
    /// Checked key lookup projection into a `HashMap<K, V>` or `BTreeMap<K, V>`.
    MapIndex {
        index_off: u32,
        index_layout: LayoutId,
        key_offset: u32,
        val_offset: u32,
        val_layout: LayoutId,
        str_ref_key: bool,
        kind: Box<MapIndexKind>,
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

/// Precomputed caller->callee raw byte copy for a [`VmOp::CallDirectFast`] argument.
#[derive(Clone, Copy, Debug)]
pub(in crate::image) struct FastParamCopy {
    pub(in crate::image) src_off: u32,
    pub(in crate::image) dst_off: u32,
    pub(in crate::image) size: u16,
    /// Caller drop-bit to clear when moving a 16-byte `VmRef` param (`u16::MAX` = bitwise Copy).
    pub(in crate::image) clear_src_bit: u16,
}

/// Side-table payload for [`VmOp::CallDirectFast`] (trivial-Copy or fast-ref callee).
#[derive(Clone, Copy, Debug)]
pub(in crate::image) struct CallDirectFastData {
    pub(in crate::image) dst_off: u32,
    pub(in crate::image) function: u32,
    pub(in crate::image) params_start: u32,
    pub(in crate::image) param_count: u16,
    pub(in crate::image) ret_size: u16,
}

/// Side-table payload for [`VmOp::CallDirect`].
#[derive(Clone, Copy, Debug)]
pub(in crate::image) struct CallDirectData {
    pub(in crate::image) dst: SlotRef,
    pub(in crate::image) function: u32,
    pub(in crate::image) args_idx: u32,
}

/// Side-table payload for [`VmOp::CallValue`].
#[derive(Clone, Copy, Debug)]
pub(in crate::image) struct CallValueData {
    pub(in crate::image) dst: SlotRef,
    pub(in crate::image) callee: SlotRef,
    pub(in crate::image) args_idx: u32,
    /// Fused inline local holding `VmCallable` (`u32::MAX` = read from `callee` register).
    pub(in crate::image) callee_local: u32,
}

/// Direct ephemeral local borrow fused from [`VmOp::BorrowLocalFast`] into a leaf [`VmOp::CallNativeRaw`].
#[derive(Clone, Copy, Debug)]
pub(in crate::image) struct DirectLocalBorrow {
    pub(in crate::image) src_off: u16,
    pub(in crate::image) hdr_idx: u16,
    /// Local alive drop-bit (`u16::MAX` when no init check is needed).
    pub(in crate::image) local_bit: u16,
    pub(in crate::image) mutable: bool,
}

/// Side-table payload for [`VmOp::CallNativeRaw`].
#[derive(Clone, Copy, Debug)]
pub(in crate::image) struct CallNativeRawData {
    pub(in crate::image) dst: SlotRef,
    pub(in crate::image) plan_idx: u32,
    pub(in crate::image) args_idx: u32,
    /// True when the linked [`super::raw_native::RawNativePlan`] never re-enters the VM.
    pub(in crate::image) is_leaf: bool,
    /// Optional fused direct local borrow for `args[0]` (skips `VmRef` & `BorrowHeader` churn).
    pub(in crate::image) direct_arg0: Option<DirectLocalBorrow>,
    /// Optional fused direct local borrow for `args[1]` (skips `VmRef` & `BorrowHeader` churn).
    pub(in crate::image) direct_arg1: Option<DirectLocalBorrow>,
}

/// Side-table payload for [`VmOp::IteratorNext`].
#[derive(Clone, Copy, Debug)]
pub(in crate::image) struct IterNextData {
    pub(in crate::image) iter: SlotRef,
    pub(in crate::image) dst: SlotRef,
    /// Link-time flag: `true` when `iter.layout_id` is `VmLayoutKind::VmCursor`.
    pub(in crate::image) is_cursor: bool,
}

/// Compact 16-byte linear-stack VM instruction compiled and optimized once per function at link time.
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
    LoadFieldChecked4 {
        dst_off: u32,
        src_off: u32,
        alive_bit: u32,
    },
    LoadFieldChecked8 {
        dst_off: u32,
        src_off: u32,
        alive_bit: u32,
    },
    LoadCapture4 {
        dst_off: u32,
        cap_off: u32,
        alive_bit: u32,
    },
    LoadCapture8 {
        dst_off: u32,
        cap_off: u32,
        alive_bit: u32,
    },
    StoreCapture4 {
        cap_off: u32,
        src_off: u32,
        alive_bit: u32,
    },
    StoreCapture8 {
        cap_off: u32,
        src_off: u32,
        alive_bit: u32,
    },
    /// Fast inline stack local borrow (`BorrowHeader::inc_borrow` + 16B `VmRef` write + drop bit).
    /// `dst_bit_mut`: bit 15 = `mutable`, bits 0..15 = destination drop bit.
    /// `local_bit`: `u16::MAX` when no init check needed, else local's single drop bit.
    BorrowLocalFast {
        dst_off: u16,
        src_off: u16,
        hdr_idx: u16,
        dst_bit_mut: u16,
        local_bit: u16,
    },
    /// Direct 4-byte Copy read through an inline `VmRef` local (+ static field offset).
    /// `place_idx == u16::MAX` signals a bare `*local` deref (no field steps).
    DerefFieldCopy4 {
        dst_off: u16,
        ref_off: u16,
        field_off: u16,
        alive_bit: u16,
        place_idx: u16,
    },
    /// Direct 8-byte Copy read through an inline `VmRef` local (+ static field offset).
    DerefFieldCopy8 {
        dst_off: u16,
        ref_off: u16,
        field_off: u16,
        alive_bit: u16,
        place_idx: u16,
    },
    /// Direct 4-byte Copy write through a mutable inline `VmRef` local (+ static field offset).
    StoreDerefFieldCopy4 {
        ref_off: u16,
        src_off: u16,
        field_off: u16,
        alive_bit: u16,
        place_idx: u16,
    },
    /// Direct 8-byte Copy write through a mutable inline `VmRef` local (+ static field offset).
    StoreDerefFieldCopy8 {
        ref_off: u16,
        src_off: u16,
        field_off: u16,
        alive_bit: u16,
        place_idx: u16,
    },
    /// Drops a single-bit inline `VmRef` slot (`bit_get` -> `bit_clear` -> `VmRef::drop_ref`).
    DropVmRef {
        ref_off: u32,
        drop_bit: u32,
    },
    /// Moves a 16-byte `VmRef` from `src_off` into `dst_off` (dropping any old live `dst` ref).
    MoveVmRef {
        dst_off: u16,
        src_off: u16,
        dst_bit: u16,
        src_bit: u16,
    },
    /// Clones a shared 16-byte `VmRef` from `src_off` into `dst_off` (checks `src_bit` live).
    CloneVmRef {
        dst_off: u16,
        src_off: u16,
        dst_bit: u16,
        src_bit: u16,
    },
    /// Drops a single-bit inline 24-byte `VmStrRef` (`&str`) slot.
    DropStrRef {
        ref_off: u32,
        drop_bit: u32,
    },
    /// Moves or clones a 24-byte `VmStrRef` from `src_off` into `dst_off` (dropping any old live `dst`).
    /// `dst_bit_clone`: bit 15 = `is_clone` (`0` = move, `1` = clone), bits 0..15 = `dst_bit`.
    CopyStrRef {
        dst_off: u16,
        src_off: u16,
        dst_bit_clone: u16,
        src_bit: u16,
    },
    /// Link-time resolved discriminant read for owned `Option<T>` / `Result<T, E>`.
    /// `tags`: bits 0..15 = `false_tag` (`None`/`Err`), bit 15 = `is_result`, bits 16..32 = `true_tag` (`Some`/`Ok`).
    ReadTagSum {
        dst_off: u32,
        src_off: u32,
        tags: u32,
    },
    /// Link-time resolved discriminant read through `&Option<T>` / `&Result<T, E>` (falls back to `cold_idx` for `Dynamic`).
    ReadTagRefSum {
        dst_off: u16,
        ref_off: u16,
        tags: u32,
        cold_idx: u16,
    },
    /// Direct `u32` discriminant read through `&Enum` (falls back to `cold_idx` for `Dynamic`).
    ReadTagRefU32 {
        dst_off: u16,
        ref_off: u16,
        cold_idx: u16,
    },
    /// Link-time resolved field/payload projection on a `VmRef` (`hdr_delta_mut`: bit 15 = `mutable`).
    ProjectRefField {
        dst_off: u16,
        src_off: u16,
        byte_off: u16,
        hdr_delta_mut: u16,
        dst_bit: u16,
        cold_idx: u16,
    },
    /// Zero-borrow-churn 4-byte Copy read through a `VmRef` register at static `byte_off`.
    ReadRefField4 {
        dst_off: u16,
        ref_off: u16,
        byte_off: u16,
        cold_idx: u16,
    },
    /// Zero-borrow-churn 8-byte Copy read through a `VmRef` register at static `byte_off`.
    ReadRefField8 {
        dst_off: u16,
        ref_off: u16,
        byte_off: u16,
        cold_idx: u16,
    },
    /// Fast 0- or 1-field `VmLayoutKind::Variant` constructor.
    /// `variant_and_payoff`: bits 0..8 = `variant`, bits 8..16 = `payload_offset`.
    /// `src_bit_and_size`: bits 0..12 = `src_drop_bit` (`0xFFF` = none), bits 12..16 = `field_size` (0/4/8).
    ConstructEnum1 {
        dst_off: u16,
        src_off: u16,
        variant_and_payoff: u16,
        dst_drop_start: u16,
        src_bit_and_size: u16,
        dst_drop_len: u16,
    },
    /// Inline `&str` (`VmStrRef`) length read.
    /// `src_bit == u32::MAX`: no drop/check.
    /// `src_bit & 0x8000_0000 != 0`: verify local drop-bit `src_bit & 0x7FFF_FFFF` is live without dropping (fused `CloneStrRef + StrSliceLen`).
    /// Otherwise: drop `VmStrRef` register using `src_bit` after reading `len`.
    StrSliceLen {
        dst_off: u32,
        src_off: u32,
        src_bit: u32,
    },
    /// Inline 4-byte bitwise-Copy `Option<T>::unwrap_or(default)` with zero drop bits.
    OptionUnwrapOr4 {
        dst_off: u16,
        opt_off: u16,
        def_off: u16,
        item_off: u16,
    },
    /// Inline 8-byte bitwise-Copy `Option<T>::unwrap_or(default)` with zero drop bits.
    OptionUnwrapOr8 {
        dst_off: u16,
        opt_off: u16,
        def_off: u16,
        item_off: u16,
    },
    /// Inline 4-byte bitwise-Copy `Vec<T>[idx]` read from an inline local `Vec<T>`.
    VecGet4 {
        dst_off: u16,
        vec_off: u16,
        idx_off: u16,
        alive_bit: u16,
    },
    /// Inline 8-byte bitwise-Copy `Vec<T>[idx]` read from an inline local `Vec<T>`.
    VecGet8 {
        dst_off: u16,
        vec_off: u16,
        idx_off: u16,
        alive_bit: u16,
    },
    DropLocal {
        local: u32,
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
    EqI32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    AddI32Imm {
        dst_off: u32,
        left_off: u32,
        imm: i32,
    },
    SubI32Imm {
        dst_off: u32,
        left_off: u32,
        imm: i32,
    },
    MulI32Imm {
        dst_off: u32,
        left_off: u32,
        imm: i32,
    },
    RemI32Imm {
        dst_off: u32,
        left_off: u32,
        imm: i32,
    },
    AddUsize {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    AddUsizeImm {
        dst_off: u32,
        left_off: u32,
        imm: u32,
    },
    /// Non-zero immediate `usize` remainder (`left % (imm as usize)`).
    RemUsizeImm {
        dst_off: u32,
        left_off: u32,
        imm: u32,
    },
    LtUsize {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    AddF64 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    SubF64 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    MulF64 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    DivF64 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    LtF64 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    LeF64 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    AddF32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    SubF32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    MulF32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    DivF32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    LtF32 {
        dst_off: u32,
        left_off: u32,
        right_off: u32,
    },
    LeF32 {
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
    Jump {
        target: u32,
    },
    Branch {
        cond_off: u32,
        then_target: u32,
        else_target: u32,
    },
    BranchIfFalse {
        cond_off: u32,
        false_target: u32,
    },
    BranchLtI32 {
        left_off: u32,
        right_off: u32,
        false_target: u32,
    },
    BranchLtI32Imm {
        left_off: u32,
        imm: i32,
        false_target: u32,
    },
    BranchLeI32 {
        left_off: u32,
        right_off: u32,
        false_target: u32,
    },
    BranchLeI32Imm {
        left_off: u32,
        imm: i32,
        false_target: u32,
    },
    BranchEqI32 {
        left_off: u32,
        right_off: u32,
        false_target: u32,
    },
    BranchEqI32Imm {
        left_off: u32,
        imm: i32,
        false_target: u32,
    },
    /// Jumps to `false_target` when `left == right` (falls through when `left != right`).
    BranchNeI32 {
        left_off: u32,
        right_off: u32,
        false_target: u32,
    },
    /// Jumps to `false_target` when `left == imm` (falls through when `left != imm`).
    BranchNeI32Imm {
        left_off: u32,
        imm: i32,
        false_target: u32,
    },
    BranchLtUsize {
        left_off: u32,
        right_off: u32,
        false_target: u32,
    },
    BranchLtF64 {
        left_off: u32,
        right_off: u32,
        false_target: u32,
    },
    BranchLtF32 {
        left_off: u32,
        right_off: u32,
        false_target: u32,
    },
    SwitchTag {
        tag_off: u32,
        table_idx: u32,
        default: u32,
    },
    IteratorNext {
        data_idx: u32,
        some_target: u32,
        none_target: u32,
    },
    CallDirect {
        call_idx: u32,
    },
    CallDirectFast {
        call_idx: u32,
    },
    CallValue {
        call_idx: u32,
    },
    CallNativeRaw {
        call_idx: u32,
    },
    Return {
        slot_idx: u32,
    },
    ReturnUnit,
    ReturnCopy4 {
        src_off: u32,
    },
    ReturnCopy8 {
        src_off: u32,
    },
    /// In-place return for `is_fast_closure_frame` / `is_fast_ref_frame` returning `()`.
    ReturnFastDropUnit,
    /// In-place return for `is_fast_closure_frame` / `is_fast_ref_frame` returning 4B Copy.
    ReturnFastDrop4 {
        src_off: u32,
    },
    /// In-place return for `is_fast_closure_frame` / `is_fast_ref_frame` returning 8B Copy.
    ReturnFastDrop8 {
        src_off: u32,
    },
    MatchFail,
    Cold {
        idx: u32,
    },
}

const _: () = assert!(std::mem::size_of::<VmOp>() == 16);

/// Out-of-line instruction payload for multi-`SlotRef` and cold operations referenced by [`VmOp::Cold`].
#[derive(Clone, Copy, Debug)]
pub(in crate::image) enum ColdOp {
    LoadString {
        dst: SlotRef,
        str_idx: u32,
    },
    LoadStrLit {
        dst: SlotRef,
        str_idx: u32,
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
    ProjectElement {
        dst: SlotRef,
        src: SlotRef,
        index: u32,
        access: MirFieldAccess,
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
    CallNative {
        dst: SlotRef,
        import: u32,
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
}

impl ColdOp {
    /// Returns `true` if this cold op can transfer control, invoke re-entrant Rils code, or exit the frame.
    #[inline]
    pub(in crate::image) const fn is_step_boundary(self) -> bool {
        matches!(
            self,
            Self::CallNative { .. }
                | Self::CallImport { .. }
                | Self::UnaryFallback { .. }
                | Self::BinaryFallback { .. }
                | Self::IntoIterator { .. }
                | Self::TryResult { .. }
        )
    }
}

/// Compiled jump table for [`VmOp::SwitchTag`].
pub(in crate::image) enum SwitchTable {
    /// O(1) indexed jump table for compact discriminants `0..targets.len()`.
    Dense(Box<[u32]>),
    /// Fallback pair list for sparse discriminants (such as host flags).
    Sparse(Box<[(u32, u32)]>),
}

impl SwitchTable {
    pub(super) const MAX_DENSE_KEY: u32 = 63;

    #[inline]
    pub(super) fn for_each_target(&self, mut f: impl FnMut(u32)) {
        match self {
            Self::Dense(targets) => {
                for &t in targets {
                    f(t);
                }
            }
            Self::Sparse(pairs) => {
                for &(_, t) in pairs {
                    f(t);
                }
            }
        }
    }

    #[inline]
    pub(super) fn remap_targets(&mut self, mut map: impl FnMut(u32) -> u32) {
        match self {
            Self::Dense(targets) => {
                for t in targets.iter_mut() {
                    *t = map(*t);
                }
            }
            Self::Sparse(pairs) => {
                for &mut (_, ref mut t) in pairs.iter_mut() {
                    *t = map(*t);
                }
            }
        }
    }
}

/// Immutable compiled and link-time optimized function body paired 1-to-1 with a [`super::FramePlan`].
pub(in crate::image) struct CompiledFunction {
    pub(in crate::image) ops: Box<[VmOp]>,
    pub(in crate::image) spans: Box<[Span]>,
    /// Number of straight-line `VmOp`s from each `pc` through the next step boundary (minimum 1).
    pub(in crate::image) straight_line_steps: Box<[u32]>,
    pub(in crate::image) cold_ops: Box<[ColdOp]>,
    pub(in crate::image) call_directs: Box<[CallDirectData]>,
    pub(in crate::image) call_values: Box<[CallValueData]>,
    pub(in crate::image) fast_calls: Box<[CallDirectFastData]>,
    pub(in crate::image) fast_param_copies: Box<[FastParamCopy]>,
    pub(in crate::image) raw_native_calls: Box<[CallNativeRawData]>,
    pub(in crate::image) iter_nexts: Box<[IterNextData]>,
    pub(in crate::image) return_slots: Box<[SlotRef]>,
    pub(in crate::image) strings: Box<[String]>,
    pub(in crate::image) i128_consts: Box<[i128]>,
    pub(in crate::image) arg_lists: Box<[Box<[SlotRef]>]>,
    pub(in crate::image) capture_lists: Box<[Box<[u32]>]>,
    pub(in crate::image) switch_tables: Box<[SwitchTable]>,
    pub(in crate::image) places: Box<[CompiledPlace]>,
    pub(in crate::image) raw_natives: Box<[super::raw_native::RawNativePlan]>,
}
