//! Link-time bound `Hash`, `PartialEq`, `Ord`, and `Clone` dispatchers for VM containers.
//!
//! Built-in types (all 12 integers, floats, `bool`, `char`, `String`, and pure built-in
//! `Tuple`/`Array`/`Option`/`Result` compositions) execute directly on raw slot bytes with
//! zero heap allocation and zero VM re-entry. User types bind their compiled trait method
//! `fn_idx` at link time and re-enter via `VirtualMachine::call_fn_raw`.

use std::{
    hash::{Hash, Hasher},
    ptr::{self, NonNull},
    rc::Rc,
};

use rils_execution::value::Value;
use rils_native::LayoutId;
use rils_stdlib::stdlib::hash::DefaultHasher as RilsDefaultHasher;
use rils_value::DynamicValue;

use crate::{
    image::{
        BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
        borrow::{BorrowHeader, VmRef, VmStrRef},
        bridge::{self, SlotReadMode},
        containers::{RawCollectionData, VmCollection, VmCollectionKind},
        raw_native::collections::IterBorrowGuard,
    },
    types::{FloatType, IntegerType, Type},
};

// ---------------------------------------------------------------------------
// Fast 64->128-bit folded multiplication hashing for internal HashMap/HashSet
// built-in buckets.
//
// Entry iteration order is stored densely in `RawHashTable::entries`, so bucket
// hash values are strictly internal and never observable by user code
// (`core::hash::DefaultHasher` remains unchanged).
// ---------------------------------------------------------------------------

const FOLD_SEED: u64 = 0x243f_6a88_85a3_08d3;
const FOLD_MULT: u64 = 0x9e37_79b9_7f4a_7c15;
const FOLD_MULT2: u64 = 0xbf58_476d_1ce4_e5b9;

#[inline(always)]
fn folded_multiply(x: u64, y: u64) -> u64 {
    let prod = u128::from(x).wrapping_mul(u128::from(y));
    (prod as u64) ^ ((prod >> 64) as u64)
}

#[inline(always)]
fn fold_mix(acc: u64, word: u64) -> u64 {
    folded_multiply(acc ^ FOLD_MULT, word ^ FOLD_MULT2)
}

#[inline(always)]
fn fold_hash_bytes(acc: u64, bytes: &[u8]) -> u64 {
    let len = bytes.len();
    if len == 0 {
        return folded_multiply(acc ^ FOLD_SEED, FOLD_MULT);
    }
    if len <= 3 {
        let word = u64::from(bytes[0])
            | (u64::from(bytes[len >> 1]) << 8)
            | (u64::from(bytes[len - 1]) << 16)
            | ((len as u64) << 24);
        return fold_mix(acc, word);
    }
    if len <= 8 {
        let lo = u64::from(u32::from_ne_bytes(bytes[..4].try_into().unwrap()));
        let hi = u64::from(u32::from_ne_bytes(bytes[len - 4..].try_into().unwrap()));
        return folded_multiply(
            acc ^ (lo | (hi << 32)) ^ FOLD_MULT,
            (len as u64) ^ FOLD_MULT2,
        );
    }
    if len <= 16 {
        let lo = u64::from_ne_bytes(bytes[..8].try_into().unwrap());
        let hi = u64::from_ne_bytes(bytes[len - 8..].try_into().unwrap());
        return folded_multiply(
            acc ^ lo ^ FOLD_MULT,
            hi ^ (len as u64).wrapping_mul(FOLD_SEED) ^ FOLD_MULT2,
        );
    }
    let mut h = folded_multiply(acc ^ (len as u64), FOLD_MULT);
    let mut rest = bytes;
    while rest.len() > 16 {
        let a = u64::from_ne_bytes(rest[..8].try_into().unwrap());
        let b = u64::from_ne_bytes(rest[8..16].try_into().unwrap());
        h = folded_multiply(h ^ a ^ FOLD_MULT, b ^ FOLD_MULT2);
        rest = &rest[16..];
    }
    let a = u64::from_ne_bytes(bytes[len - 16..len - 8].try_into().unwrap());
    let b = u64::from_ne_bytes(bytes[len - 8..].try_into().unwrap());
    folded_multiply(h ^ a ^ FOLD_MULT, b ^ FOLD_MULT2)
}

#[inline(always)]
pub(in crate::image) fn hash_str_bytes(s: &str) -> u64 {
    fold_hash_bytes(FOLD_SEED, s.as_bytes())
}

#[inline(always)]
pub(in crate::image) fn hash_i32(v: i32) -> u64 {
    fold_mix(FOLD_SEED, v as i64 as u64)
}

#[inline(always)]
pub(in crate::image) fn hash_i64(v: i64) -> u64 {
    fold_mix(FOLD_SEED, v as u64)
}

#[inline(always)]
pub(in crate::image) fn hash_usize(v: usize) -> u64 {
    fold_mix(FOLD_SEED, v as u64)
}

// ---------------------------------------------------------------------------
// Link-time trait method lookup helper
// ---------------------------------------------------------------------------

fn find_trait_impl_method(
    module: &BytecodeModule,
    ty: &Type,
    trait_name: &str,
    method: &str,
    param_check: impl Fn(&crate::image::BytecodeFunction) -> bool,
) -> Option<usize> {
    let ty_text = ty.to_string();
    let short_target = match ty {
        Type::Named { name, .. } => Some(name.as_str()),
        _ => None,
    };
    // Exact concrete target match takes precedence over generic base-name match.
    for pass in 0..2 {
        for implementation in &module.trait_implementations {
            let target_matches = if pass == 0 {
                implementation.target == ty_text
            } else {
                short_target.is_some_and(|short| implementation.target == short)
            };
            if !target_matches
                || !crate::runtime_builtins::same_trait(&implementation.trait_name, trait_name)
            {
                continue;
            }
            if let Some(&fn_idx) = implementation.methods.get(method)
                && param_check(&module.functions[fn_idx])
            {
                return Some(fn_idx);
            }
            let mut matched = None;
            for (name, fn_idx) in &implementation.generic_methods {
                let fn_idx = *fn_idx;
                if name == method && param_check(&module.functions[fn_idx]) {
                    if matched.is_some() {
                        return None; // ambiguous -> dynamic fallback
                    }
                    matched = Some(fn_idx);
                }
            }
            if matched.is_some() {
                return matched;
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// HashDispatch
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(in crate::image) enum HashDispatch {
    Unit,
    Bool,
    Char,
    Int(IntegerType),
    String,
    StrRef,
    Tuple(Box<[(u32, HashDispatch)]>),
    Array {
        length: usize,
        stride: u32,
        item: Box<HashDispatch>,
    },
    Option {
        item_offset: u32,
        item: Box<HashDispatch>,
    },
    Result {
        payload_offset: u32,
        ok: Box<HashDispatch>,
        err: Box<HashDispatch>,
    },
    Vec {
        item: Box<HashDispatch>,
    },
    Script {
        fn_idx: usize,
        key_ref_layout: LayoutId,
        hasher_ref_layout: LayoutId,
    },
    DynamicFallback(LayoutId),
}

impl HashDispatch {
    pub(in crate::image) fn resolve(
        layout_id: LayoutId,
        layouts: &LayoutTable,
        module: &BytecodeModule,
    ) -> Self {
        let layout = layouts.get(layout_id);
        // Check user trait impls first for named records/enums.
        if matches!(
            layout.kind,
            VmLayoutKind::Record { .. } | VmLayoutKind::Variant { .. }
        ) {
            if let Some(fn_idx) = find_trait_impl_method(
                module,
                &layout.ty,
                "core::hash::Hash",
                "hash",
                |f| {
                    f.parameter_count == 2
                        && matches!(
                            &f.parameter_types[1],
                            Type::Reference { mutable: true, inner }
                                if matches!(inner.as_ref(), Type::Named { name, .. } if name == "DefaultHasher")
                        )
                },
            ) {
                let f = &module.functions[fn_idx];
                if let (Some(key_ref_layout), Some(hasher_ref_layout)) = (
                    layouts.layout_id(&f.parameter_types[0]),
                    layouts.layout_id(&f.parameter_types[1]),
                ) {
                    return Self::Script {
                        fn_idx,
                        key_ref_layout,
                        hasher_ref_layout,
                    };
                }
            }
            return Self::DynamicFallback(layout_id);
        }
        match &layout.kind {
            VmLayoutKind::Unit => Self::Unit,
            VmLayoutKind::Bool => Self::Bool,
            VmLayoutKind::Char => Self::Char,
            VmLayoutKind::Integer(kind) => Self::Int(*kind),
            VmLayoutKind::String => Self::String,
            VmLayoutKind::StrRef => Self::StrRef,
            VmLayoutKind::Tuple { fields, .. } => {
                let mut parts = Vec::with_capacity(fields.len());
                for f in fields {
                    let sub = Self::resolve(f.layout_id, layouts, module);
                    if !sub.is_builtin() {
                        return Self::DynamicFallback(layout_id);
                    }
                    parts.push((f.offset, sub));
                }
                Self::Tuple(parts.into_boxed_slice())
            }
            VmLayoutKind::Array {
                item,
                length,
                stride,
                ..
            } => {
                let sub = Self::resolve(*item, layouts, module);
                if sub.is_builtin() {
                    Self::Array {
                        length: *length,
                        stride: *stride,
                        item: Box::new(sub),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            VmLayoutKind::Option { item, item_offset } => {
                let sub = Self::resolve(*item, layouts, module);
                if sub.is_builtin() {
                    Self::Option {
                        item_offset: *item_offset,
                        item: Box::new(sub),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } => {
                let ok_d = Self::resolve(*ok, layouts, module);
                let err_d = Self::resolve(*err, layouts, module);
                if ok_d.is_builtin() && err_d.is_builtin() {
                    Self::Result {
                        payload_offset: *payload_offset,
                        ok: Box::new(ok_d),
                        err: Box::new(err_d),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            VmLayoutKind::VmCollection {
                kind: VmCollectionKind::Vec,
                entry_layout: Some(elem),
                ..
            } => Self::Vec {
                item: Box::new(Self::resolve(*elem, layouts, module)),
            },
            _ => Self::DynamicFallback(layout_id),
        }
    }

    #[inline]
    pub(in crate::image) fn is_builtin(&self) -> bool {
        match self {
            Self::Script { .. } | Self::DynamicFallback(_) => false,
            Self::Vec { item } => item.is_builtin(),
            _ => true,
        }
    }

    #[inline]
    pub(in crate::image) unsafe fn hash_builtin(&self, ptr: *const u8) -> u64 {
        unsafe { self.hash_builtin_acc(FOLD_SEED, ptr) }
    }

    unsafe fn hash_builtin_acc(&self, acc: u64, ptr: *const u8) -> u64 {
        match self {
            Self::Unit => fold_mix(acc, 0),
            Self::Bool => fold_mix(acc, u64::from(unsafe { *ptr.cast::<bool>() })),
            Self::Char => fold_mix(
                acc,
                u64::from(unsafe { ptr::read(ptr.cast::<char>()) as u32 }),
            ),
            Self::Int(kind) => {
                let w = match kind {
                    IntegerType::I8 => (unsafe { *ptr.cast::<i8>() }) as i64 as u64,
                    IntegerType::I16 => (unsafe { ptr::read(ptr.cast::<i16>()) }) as i64 as u64,
                    IntegerType::I32 => (unsafe { ptr::read(ptr.cast::<i32>()) }) as i64 as u64,
                    IntegerType::I64 => (unsafe { ptr::read(ptr.cast::<i64>()) }) as u64,
                    IntegerType::Isize => (unsafe { ptr::read(ptr.cast::<isize>()) }) as i64 as u64,
                    IntegerType::U8 => u64::from(unsafe { *ptr }),
                    IntegerType::U16 => u64::from(unsafe { ptr::read(ptr.cast::<u16>()) }),
                    IntegerType::U32 => u64::from(unsafe { ptr::read(ptr.cast::<u32>()) }),
                    IntegerType::U64 => unsafe { ptr::read(ptr.cast::<u64>()) },
                    IntegerType::Usize => (unsafe { ptr::read(ptr.cast::<usize>()) }) as u64,
                    IntegerType::I128 => {
                        let v = (unsafe { ptr::read(ptr.cast::<i128>()) }) as u128;
                        return fold_mix(fold_mix(acc, v as u64), (v >> 64) as u64);
                    }
                    IntegerType::U128 => {
                        let v = unsafe { ptr::read(ptr.cast::<u128>()) };
                        return fold_mix(fold_mix(acc, v as u64), (v >> 64) as u64);
                    }
                };
                fold_mix(acc, w)
            }
            Self::String => {
                let s = unsafe { &*ptr.cast::<VmString>() };
                fold_hash_bytes(acc, s.as_bytes())
            }
            Self::StrRef => {
                let s = unsafe { (*ptr.cast::<VmStrRef>()).as_str() };
                fold_hash_bytes(acc, s.as_bytes())
            }
            Self::Tuple(fields) => {
                let mut h = acc;
                for (off, sub) in fields {
                    h = unsafe { sub.hash_builtin_acc(h, ptr.add(*off as usize)) };
                }
                h
            }
            Self::Array {
                length,
                stride,
                item,
            } => {
                let mut h = fold_mix(acc, *length as u64);
                for i in 0..*length {
                    h = unsafe { item.hash_builtin_acc(h, ptr.add(i * (*stride as usize))) };
                }
                h
            }
            Self::Option { item_offset, item } => {
                let tag = unsafe { *ptr };
                let h = fold_mix(acc, u64::from(tag));
                if tag == 1 {
                    unsafe { item.hash_builtin_acc(h, ptr.add(*item_offset as usize)) }
                } else {
                    h
                }
            }
            Self::Result {
                payload_offset,
                ok,
                err,
            } => {
                let tag = unsafe { ptr::read(ptr.cast::<u32>()) };
                let h = fold_mix(acc, u64::from(tag));
                let payload = unsafe { ptr.add(*payload_offset as usize) };
                if tag == 0 {
                    unsafe { ok.hash_builtin_acc(h, payload) }
                } else {
                    unsafe { err.hash_builtin_acc(h, payload) }
                }
            }
            Self::Vec { item } => {
                let col = unsafe { &*ptr.cast::<VmCollection>() };
                let RawCollectionData::Vec(buf) = (unsafe { &*col.cell().data.get() }) else {
                    unreachable!("expected Vec backing in HashDispatch::Vec");
                };
                let mut h = fold_mix(acc, buf.len() as u64);
                for i in 0..buf.len() {
                    h = unsafe { item.hash_builtin_acc(h, buf.elem_ptr(i)) };
                }
                h
            }
            Self::Script { .. } | Self::DynamicFallback(_) => unreachable!(),
        }
    }

    pub(in crate::image) unsafe fn hash_vm(
        &self,
        vm: &mut VirtualMachine<'_>,
        ptr: *const u8,
        span: Span,
    ) -> Result<u64, BytecodeError> {
        match self {
            Self::Script {
                fn_idx,
                key_ref_layout,
                hasher_ref_layout,
            } => {
                let hasher_dyn_layout = vm
                    .linked
                    .native_context
                    .layout(&Type::named("DefaultHasher"))
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let mut hasher_val = crate::runtime_builtins::publish_native(
                    DynamicValue::from_rust(hasher_dyn_layout, RilsDefaultHasher::new())
                        .map_err(|msg| BytecodeError::new(msg, span))?,
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let cur_depth = vm.frame().depth;
                let key_hdr = BorrowHeader::with_coarse(cur_depth, 0, true);
                let hasher_hdr = BorrowHeader::with_coarse(cur_depth, 0, true);
                let key_ref = unsafe {
                    VmRef::new_stack(
                        NonNull::new_unchecked(ptr.cast_mut()),
                        &key_hdr as *const BorrowHeader,
                        false,
                    )
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let hasher_ref = unsafe {
                    VmRef::new_stack(
                        NonNull::new_unchecked((&mut hasher_val as *mut Value).cast::<u8>()),
                        &hasher_hdr as *const BorrowHeader,
                        true,
                    )
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let mut unit = 0u8;
                unsafe {
                    vm.call_fn_raw(
                        *fn_idx,
                        &[
                            ((&key_ref as *const VmRef).cast::<u8>(), *key_ref_layout),
                            (
                                (&hasher_ref as *const VmRef).cast::<u8>(),
                                *hasher_ref_layout,
                            ),
                        ],
                        &[],
                        &mut unit as *mut u8,
                        span,
                    )?;
                }
                let digest = crate::runtime_builtins::read_native(&hasher_val, |read| {
                    read.with_rust::<RilsDefaultHasher, _>(Hasher::finish)
                })
                .map_err(|msg| BytecodeError::new(msg, span))?;
                Ok(digest)
            }
            Self::Vec { item } if !item.is_builtin() => {
                let cell = Rc::clone(unsafe { &*ptr.cast::<VmCollection>() }.cell());
                let len = unsafe { &*cell.data.get() }.len();
                let _guard = IterBorrowGuard::acquire(&cell, span)?;
                let mut h = fold_mix(FOLD_SEED, len as u64);
                for i in 0..len {
                    let elem_ptr = {
                        let RawCollectionData::Vec(buf) = (unsafe { &*cell.data.get() }) else {
                            unreachable!("expected Vec backing in HashDispatch::Vec");
                        };
                        unsafe { buf.elem_ptr(i) }
                    };
                    let elem_hash = unsafe { item.hash_vm(vm, elem_ptr, span) }?;
                    h = fold_mix(h, elem_hash);
                }
                Ok(h)
            }
            Self::DynamicFallback(layout_id) => {
                let val = unsafe {
                    bridge::slot_to_value_mode(ptr, *layout_id, SlotReadMode::Snapshot, vm.linked)
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                // Prefer script Hash impl if present via invoke_context_trait.
                let hasher_dyn_layout = vm
                    .linked
                    .native_context
                    .layout(&Type::named("DefaultHasher"))
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let state = crate::runtime_builtins::publish_native(
                    DynamicValue::from_rust(hasher_dyn_layout, RilsDefaultHasher::new())
                        .map_err(|msg| BytecodeError::new(msg, span))?,
                )
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let state_slot = std::rc::Rc::new(std::cell::RefCell::new(
                    rils_execution::environment::StorageSlot::uninitialized(true),
                ));
                state_slot.borrow_mut().initialize(state);
                let state_ref = Value::from_reference(std::rc::Rc::new(
                    rils_execution::value::ReferenceValue::new_storage(
                        std::rc::Rc::clone(&state_slot),
                        true,
                    ),
                ));
                let hashed = if vm
                    .invoke_context_trait(
                        &val,
                        &Type::named("core::hash::Hash"),
                        "hash",
                        vec![state_ref.clone()],
                        span,
                    )?
                    .is_some()
                {
                    true
                } else if let Some(hash_symbol) =
                    rils_builtins::builtin_member("core::hash::Hash", "hash")
                        .and_then(|m| m.native_symbol)
                {
                    let val_slot = std::rc::Rc::new(std::cell::RefCell::new(
                        rils_execution::environment::StorageSlot::uninitialized(false),
                    ));
                    val_slot.borrow_mut().initialize(val.clone());
                    let val_ref = Value::from_reference(std::rc::Rc::new(
                        rils_execution::value::ReferenceValue::new_storage(val_slot, false),
                    ));
                    let declarations = std::rc::Rc::clone(&vm.linked.native_context);
                    match crate::runtime_builtins::call_native_context_symbol_with_declarations(
                        hash_symbol,
                        &[val_ref, state_ref],
                        &declarations,
                        &mut |receiver, trait_name, method, arguments| {
                            vm.invoke_context_trait(receiver, trait_name, method, arguments, span)
                        },
                    ) {
                        Some(Ok(_)) => true,
                        Some(Err(crate::runtime_builtins::NativeCallError::Callback(e))) => {
                            return Err(e);
                        }
                        Some(Err(crate::runtime_builtins::NativeCallError::Bridge(_))) | None => {
                            false
                        }
                    }
                } else {
                    false
                };
                if hashed {
                    let finished = {
                        let guard = state_slot.borrow();
                        let state_val = guard.peek_raw().ok_or_else(|| {
                            BytecodeError::new("hasher state uninitialized", span)
                        })?;
                        crate::runtime_builtins::read_native(state_val, |read| {
                            read.with_rust::<RilsDefaultHasher, _>(Hasher::finish)
                        })
                        .map_err(|msg| BytecodeError::new(msg, span))?
                    };
                    return Ok(finished);
                }
                val.type_name().hash(&mut hasher);
                Ok(hasher.finish())
            }
            _ => Ok(unsafe { self.hash_builtin(ptr) }),
        }
    }
}

// ---------------------------------------------------------------------------
// EqDispatch
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(in crate::image) enum EqDispatch {
    Unit,
    Bool,
    Char,
    Int(IntegerType),
    Float(FloatType),
    String,
    StrRef,
    Tuple(Box<[(u32, EqDispatch)]>),
    Array {
        length: usize,
        stride: u32,
        item: Box<EqDispatch>,
    },
    Option {
        item_offset: u32,
        item: Box<EqDispatch>,
    },
    Result {
        payload_offset: u32,
        ok: Box<EqDispatch>,
        err: Box<EqDispatch>,
    },
    Vec {
        item: Box<EqDispatch>,
    },
    OrderedCollection {
        item: Box<EqDispatch>,
    },
    HashCollection {
        is_map: bool,
        key_offset: u32,
        val_offset: u32,
        key_hash: Box<HashDispatch>,
        key_eq: Box<EqDispatch>,
        val_eq: Option<Box<EqDispatch>>,
    },
    Script {
        fn_idx: usize,
        ref_layout: LayoutId,
    },
    DynamicFallback(LayoutId),
}

impl EqDispatch {
    pub(in crate::image) fn resolve(
        layout_id: LayoutId,
        layouts: &LayoutTable,
        module: &BytecodeModule,
    ) -> Self {
        let layout = layouts.get(layout_id);
        if matches!(
            layout.kind,
            VmLayoutKind::Record { .. } | VmLayoutKind::Variant { .. }
        ) {
            if let Some(fn_idx) =
                find_trait_impl_method(module, &layout.ty, "core::cmp::PartialEq", "eq", |f| {
                    f.parameter_count == 2
                        && f.parameter_types[0] == f.parameter_types[1]
                        && f.return_type == Type::Bool
                })
            {
                if let Some(ref_layout) =
                    layouts.layout_id(&module.functions[fn_idx].parameter_types[0])
                {
                    return Self::Script { fn_idx, ref_layout };
                }
            }
            return Self::DynamicFallback(layout_id);
        }
        match &layout.kind {
            VmLayoutKind::Unit => Self::Unit,
            VmLayoutKind::Bool => Self::Bool,
            VmLayoutKind::Char => Self::Char,
            VmLayoutKind::Integer(kind) => Self::Int(*kind),
            VmLayoutKind::Float(kind) => Self::Float(*kind),
            VmLayoutKind::String => Self::String,
            VmLayoutKind::StrRef => Self::StrRef,
            VmLayoutKind::Tuple { fields, .. } => {
                let mut parts = Vec::with_capacity(fields.len());
                for f in fields {
                    let sub = Self::resolve(f.layout_id, layouts, module);
                    if !sub.is_builtin() {
                        return Self::DynamicFallback(layout_id);
                    }
                    parts.push((f.offset, sub));
                }
                Self::Tuple(parts.into_boxed_slice())
            }
            VmLayoutKind::Array {
                item,
                length,
                stride,
                ..
            } => {
                let sub = Self::resolve(*item, layouts, module);
                if sub.is_builtin() {
                    Self::Array {
                        length: *length,
                        stride: *stride,
                        item: Box::new(sub),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            VmLayoutKind::Option { item, item_offset } => {
                let sub = Self::resolve(*item, layouts, module);
                if sub.is_builtin() {
                    Self::Option {
                        item_offset: *item_offset,
                        item: Box::new(sub),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } => {
                let ok_d = Self::resolve(*ok, layouts, module);
                let err_d = Self::resolve(*err, layouts, module);
                if ok_d.is_builtin() && err_d.is_builtin() {
                    Self::Result {
                        payload_offset: *payload_offset,
                        ok: Box::new(ok_d),
                        err: Box::new(err_d),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            VmLayoutKind::VmCollection {
                kind: VmCollectionKind::Vec,
                entry_layout: Some(elem),
                ..
            } => Self::Vec {
                item: Box::new(Self::resolve(*elem, layouts, module)),
            },
            VmLayoutKind::VmCollection {
                kind: VmCollectionKind::BTreeMap | VmCollectionKind::BTreeSet,
                entry_layout: Some(elem),
                ..
            } => Self::OrderedCollection {
                item: Box::new(Self::resolve(*elem, layouts, module)),
            },
            VmLayoutKind::VmCollection {
                kind: VmCollectionKind::HashMap,
                entry_layout: Some(entry),
                key_layout: Some(key_layout),
                val_layout: Some(val_layout),
                ..
            } => {
                if let VmLayoutKind::Tuple { fields, .. } = &layouts.get(*entry).kind
                    && fields.len() == 2
                {
                    Self::HashCollection {
                        is_map: true,
                        key_offset: fields[0].offset,
                        val_offset: fields[1].offset,
                        key_hash: Box::new(HashDispatch::resolve(*key_layout, layouts, module)),
                        key_eq: Box::new(Self::resolve(*key_layout, layouts, module)),
                        val_eq: Some(Box::new(Self::resolve(*val_layout, layouts, module))),
                    }
                } else {
                    Self::DynamicFallback(layout_id)
                }
            }
            VmLayoutKind::VmCollection {
                kind: VmCollectionKind::HashSet,
                entry_layout: Some(elem),
                ..
            } => Self::HashCollection {
                is_map: false,
                key_offset: 0,
                val_offset: 0,
                key_hash: Box::new(HashDispatch::resolve(*elem, layouts, module)),
                key_eq: Box::new(Self::resolve(*elem, layouts, module)),
                val_eq: None,
            },
            _ => Self::DynamicFallback(layout_id),
        }
    }

    #[inline]
    pub(in crate::image) fn is_builtin(&self) -> bool {
        match self {
            Self::Script { .. } | Self::DynamicFallback(_) | Self::HashCollection { .. } => false,
            Self::Vec { item } | Self::OrderedCollection { item } => item.is_builtin(),
            _ => true,
        }
    }

    #[inline]
    pub(in crate::image) unsafe fn eq_builtin(&self, a: *const u8, b: *const u8) -> bool {
        match self {
            Self::Unit => true,
            Self::Bool => unsafe { *a.cast::<bool>() == *b.cast::<bool>() },
            Self::Char => unsafe { ptr::read(a.cast::<char>()) == ptr::read(b.cast::<char>()) },
            Self::Int(kind) => match kind {
                IntegerType::I8 => unsafe { *a.cast::<i8>() == *b.cast::<i8>() },
                IntegerType::I16 => unsafe {
                    ptr::read(a.cast::<i16>()) == ptr::read(b.cast::<i16>())
                },
                IntegerType::I32 => unsafe {
                    ptr::read(a.cast::<i32>()) == ptr::read(b.cast::<i32>())
                },
                IntegerType::I64 => unsafe {
                    ptr::read(a.cast::<i64>()) == ptr::read(b.cast::<i64>())
                },
                IntegerType::I128 => unsafe {
                    ptr::read(a.cast::<i128>()) == ptr::read(b.cast::<i128>())
                },
                IntegerType::Isize => unsafe {
                    ptr::read(a.cast::<isize>()) == ptr::read(b.cast::<isize>())
                },
                IntegerType::U8 => unsafe { *a == *b },
                IntegerType::U16 => unsafe {
                    ptr::read(a.cast::<u16>()) == ptr::read(b.cast::<u16>())
                },
                IntegerType::U32 => unsafe {
                    ptr::read(a.cast::<u32>()) == ptr::read(b.cast::<u32>())
                },
                IntegerType::U64 => unsafe {
                    ptr::read(a.cast::<u64>()) == ptr::read(b.cast::<u64>())
                },
                IntegerType::U128 => unsafe {
                    ptr::read(a.cast::<u128>()) == ptr::read(b.cast::<u128>())
                },
                IntegerType::Usize => unsafe {
                    ptr::read(a.cast::<usize>()) == ptr::read(b.cast::<usize>())
                },
            },
            Self::Float(FloatType::F32) => unsafe {
                ptr::read(a.cast::<f32>()) == ptr::read(b.cast::<f32>())
            },
            Self::Float(FloatType::F64) => unsafe {
                ptr::read(a.cast::<f64>()) == ptr::read(b.cast::<f64>())
            },
            Self::String => unsafe { *a.cast::<VmString>() == *b.cast::<VmString>() },
            Self::StrRef => unsafe {
                (*a.cast::<VmStrRef>()).as_str() == (*b.cast::<VmStrRef>()).as_str()
            },
            Self::Tuple(fields) => fields.iter().all(|(off, sub)| unsafe {
                sub.eq_builtin(a.add(*off as usize), b.add(*off as usize))
            }),
            Self::Array {
                length,
                stride,
                item,
            } => (0..*length).all(|i| unsafe {
                let off = i * (*stride as usize);
                item.eq_builtin(a.add(off), b.add(off))
            }),
            Self::Option { item_offset, item } => {
                let ta = unsafe { *a };
                let tb = unsafe { *b };
                ta == tb
                    && (ta == 0
                        || unsafe {
                            item.eq_builtin(
                                a.add(*item_offset as usize),
                                b.add(*item_offset as usize),
                            )
                        })
            }
            Self::Result {
                payload_offset,
                ok,
                err,
            } => {
                let ta = unsafe { ptr::read(a.cast::<u32>()) };
                let tb = unsafe { ptr::read(b.cast::<u32>()) };
                if ta != tb {
                    return false;
                }
                let off = *payload_offset as usize;
                if ta == 0 {
                    unsafe { ok.eq_builtin(a.add(off), b.add(off)) }
                } else {
                    unsafe { err.eq_builtin(a.add(off), b.add(off)) }
                }
            }
            Self::Vec { item } => {
                let ca = unsafe { &*a.cast::<VmCollection>() };
                let cb = unsafe { &*b.cast::<VmCollection>() };
                let (RawCollectionData::Vec(ba), RawCollectionData::Vec(bb)) =
                    (unsafe { &*ca.cell().data.get() }, unsafe {
                        &*cb.cell().data.get()
                    })
                else {
                    unreachable!("expected Vec backing in EqDispatch::Vec");
                };
                if ba.len() != bb.len() {
                    return false;
                }
                for i in 0..ba.len() {
                    if !unsafe { item.eq_builtin(ba.elem_ptr(i), bb.elem_ptr(i)) } {
                        return false;
                    }
                }
                true
            }
            Self::OrderedCollection { item } => unsafe {
                collection_ops::eq_ordered_builtin(item, a, b)
            },
            Self::Script { .. } | Self::DynamicFallback(_) | Self::HashCollection { .. } => {
                unreachable!()
            }
        }
    }

    pub(in crate::image) unsafe fn eq_vm(
        &self,
        vm: &mut VirtualMachine<'_>,
        a: *const u8,
        b: *const u8,
        span: Span,
    ) -> Result<bool, BytecodeError> {
        match self {
            Self::Script { fn_idx, ref_layout } => {
                let cur_depth = vm.frame().depth;
                let hdr_a = BorrowHeader::with_coarse(cur_depth, 0, true);
                let hdr_b = BorrowHeader::with_coarse(cur_depth, 0, true);
                let ref_a = unsafe {
                    VmRef::new_stack(
                        NonNull::new_unchecked(a.cast_mut()),
                        &hdr_a as *const BorrowHeader,
                        false,
                    )
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let ref_b = unsafe {
                    VmRef::new_stack(
                        NonNull::new_unchecked(b.cast_mut()),
                        &hdr_b as *const BorrowHeader,
                        false,
                    )
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let mut result = false;
                unsafe {
                    vm.call_fn_raw(
                        *fn_idx,
                        &[
                            ((&ref_a as *const VmRef).cast::<u8>(), *ref_layout),
                            ((&ref_b as *const VmRef).cast::<u8>(), *ref_layout),
                        ],
                        &[],
                        (&mut result as *mut bool).cast::<u8>(),
                        span,
                    )?;
                }
                Ok(result)
            }
            Self::Vec { item } if !item.is_builtin() => {
                let cell_a = Rc::clone(unsafe { &*a.cast::<VmCollection>() }.cell());
                let cell_b = Rc::clone(unsafe { &*b.cast::<VmCollection>() }.cell());
                let len_a = unsafe { &*cell_a.data.get() }.len();
                let len_b = unsafe { &*cell_b.data.get() }.len();
                if len_a != len_b {
                    return Ok(false);
                }
                let _ga = IterBorrowGuard::acquire(&cell_a, span)?;
                let _gb = IterBorrowGuard::acquire(&cell_b, span)?;
                for i in 0..len_a {
                    let pa = {
                        let RawCollectionData::Vec(buf) = (unsafe { &*cell_a.data.get() }) else {
                            unreachable!("expected Vec backing in EqDispatch::Vec");
                        };
                        unsafe { buf.elem_ptr(i) }
                    };
                    let pb = {
                        let RawCollectionData::Vec(buf) = (unsafe { &*cell_b.data.get() }) else {
                            unreachable!("expected Vec backing in EqDispatch::Vec");
                        };
                        unsafe { buf.elem_ptr(i) }
                    };
                    if !unsafe { item.eq_vm(vm, pa, pb, span) }? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Self::OrderedCollection { item } if !item.is_builtin() => unsafe {
                collection_ops::eq_ordered_vm(item, vm, a, b, span)
            },
            Self::HashCollection {
                is_map,
                key_offset,
                val_offset,
                key_hash,
                key_eq,
                val_eq,
            } => unsafe {
                collection_ops::eq_hash_vm(
                    *is_map,
                    *key_offset,
                    *val_offset,
                    key_hash,
                    key_eq,
                    val_eq.as_deref(),
                    vm,
                    a,
                    b,
                    span,
                )
            },
            Self::DynamicFallback(layout_id) => {
                let va = unsafe {
                    bridge::slot_to_value_mode(a, *layout_id, SlotReadMode::Snapshot, vm.linked)
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let vb = unsafe {
                    bridge::slot_to_value_mode(b, *layout_id, SlotReadMode::Snapshot, vm.linked)
                }
                .map_err(|msg| BytecodeError::new(msg, span))?;
                let decls = std::rc::Rc::clone(&vm.linked.native_context);
                crate::runtime_builtins::test_partial_equal(
                    &va,
                    &vb,
                    false,
                    &decls,
                    &mut |receiver, trait_name, method, arguments| {
                        vm.invoke_context_trait(receiver, trait_name, method, arguments, span)
                    },
                )
                .map_err(|err| match err {
                    crate::runtime_builtins::NativeCallError::Bridge(msg) => {
                        BytecodeError::new(msg, span)
                    }
                    crate::runtime_builtins::NativeCallError::Callback(e) => e,
                })
            }
            _ => Ok(unsafe { self.eq_builtin(a, b) }),
        }
    }
}

mod collection_ops;
mod ord_clone;
pub(in crate::image) use ord_clone::{CloneDispatch, OrdDispatch};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_hash_spreads_aligned_integers_across_power_of_two_buckets() {
        // Aligned multiples of 8 previously mapped exclusively to bucket indices divisible by 8
        // under single-word `fx_mix` (`(0 ^ (k*8)) * FX_K`). Folded 128-bit multiplication
        // must distribute low bits uniformly across all buckets.
        let mut used = [false; 64];
        for k in 0..256u64 {
            let h = fold_mix(FOLD_SEED, k * 8);
            used[(h as usize) & 63] = true;
        }
        let occupied = used.iter().filter(|&&b| b).count();
        assert!(
            occupied >= 56,
            "expected aligned integer keys to cover most of 64 buckets, got only {occupied}"
        );

        let mut odd_count = 0usize;
        for k in 0..256u64 {
            let h = fold_mix(FOLD_SEED, k * 2);
            if (h & 1) == 1 {
                odd_count += 1;
            }
        }
        assert!(
            (90..=166).contains(&odd_count),
            "expected even keys to produce balanced parity bits, got {odd_count}/256 odd hashes"
        );
    }

    #[test]
    fn folded_hash_bytes_covers_all_length_tiers_and_avoids_trivial_collisions() {
        let samples = [
            "",
            "a",
            "ab",
            "abc",
            "abcd",
            "abcde",
            "abcdef",
            "abcdefg",
            "abcdefgh",
            "abcdefghi",
            "key_alpha_00",
            "key_alpha_01",
            "key_granite_30",
            "1234567890123456",
            "12345678901234567",
            "12345678901234567890123",
            "123456789012345678901234",
            "a_much_longer_key_spanning_multiple_sixteen_byte_blocks_00",
            "a_much_longer_key_spanning_multiple_sixteen_byte_blocks_01",
        ];
        let mut hashes = std::collections::HashSet::new();
        for s in samples {
            assert!(
                hashes.insert(hash_str_bytes(s)),
                "unexpected hash collision for `{s}`"
            );
        }
        // Distinct repeated-character lengths must never collide despite overlapping reads.
        assert_ne!(hash_str_bytes("aaaa"), hash_str_bytes("aaaaa"));
        assert_ne!(hash_str_bytes("aaaaaaaa"), hash_str_bytes("aaaaaaaaa"));
        assert_ne!(
            hash_str_bytes("aaaaaaaaaaaaaaaa"),
            hash_str_bytes("aaaaaaaaaaaaaaaaa")
        );
    }
}
