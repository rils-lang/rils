//! Relocatable per-function incremental MIR caching, dependency validation, and disk persistence.

mod codec;
pub(crate) mod relocate;
pub(crate) use relocate::remap_mir_function_ids_strict;

use std::collections::{HashMap, HashSet};

use crate::{
    hir::{FunctionId, HirFunction, TypeId},
    mir::MirFunction,
    source::SourceId,
    types::{FunctionSignature, Type},
};

/// Schema version baked into every cached function key and `.rilsmir` file header.
pub const INCREMENTAL_COMPILER_SCHEMA_VERSION: u32 = 2;

/// Upper bound on cached MIR units retained in a single cache instance.
const MAX_RETAINED_UNITS: usize = 16_384;

/// Fast, deterministic 128-bit FNV-1a streaming hasher for build fingerprints.
#[derive(Clone, Copy, Debug)]
pub struct Fingerprint128(u128);

impl Default for Fingerprint128 {
    fn default() -> Self {
        Self::new()
    }
}

impl Fingerprint128 {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

    pub const fn new() -> Self {
        Self(Self::OFFSET_BASIS)
    }

    #[inline]
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &byte in bytes {
            h ^= u128::from(byte);
            h = h.wrapping_mul(Self::PRIME);
        }
        self.0 = h;
    }

    #[inline]
    pub fn write_u8(&mut self, value: u8) {
        self.write_bytes(&[value]);
    }

    #[inline]
    pub fn write_u32(&mut self, value: u32) {
        self.write_bytes(&value.to_le_bytes());
    }

    #[inline]
    pub fn write_u64(&mut self, value: u64) {
        self.write_bytes(&value.to_le_bytes());
    }

    #[inline]
    pub fn write_u128(&mut self, value: u128) {
        self.write_bytes(&value.to_le_bytes());
    }

    #[inline]
    pub fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    #[inline]
    pub fn write_str(&mut self, value: &str) {
        self.write_usize(value.len());
        self.write_bytes(value.as_bytes());
    }

    #[inline]
    pub fn finish(self) -> u128 {
        self.0
    }
}

/// Statistics collected during one incremental compilation pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IncrementalLoweringStats {
    pub total_non_generic_functions: usize,
    pub reused_functions: usize,
    pub recompiled_functions: usize,
}

/// Side effects recorded while lowering a single non-generic function body so cache hits
/// replay the exact same demands into trait/generic instantiation tables.
#[derive(Clone, Debug, Default)]
pub(crate) struct FunctionSideEffects {
    pub(crate) concrete_types: Vec<Type>,
    pub(crate) callbacks: Vec<(String, String, Vec<Type>)>,
    pub(crate) trait_instances: Vec<(Type, Type)>,
}

/// A relocatable, dependency-checked cached `MirFunction` unit together with its owned local
/// closures and symbolic relocation tables.
#[derive(Clone)]
pub(crate) struct CachedMirUnit {
    pub(crate) mir_function: MirFunction,
    /// `(raw_id_when_cached, nested_mir_function)` for local functions / closures owned by this unit.
    pub(crate) nested_closures: Vec<(FunctionId, MirFunction)>,
    /// `(raw_id_when_cached, canonical_callee_key, callee_sig_hash)` for static direct callees.
    pub(crate) direct_call_demands: Vec<(FunctionId, String, u128)>,
    /// `(type_id_when_cached, canonical_type_name, type_def_hash)` for referenced nominal types.
    pub(crate) type_demands: Vec<(TypeId, String, u128)>,
    /// `(slot_when_cached, binding_key, slot_decl_hash)` for referenced `const`/`static`/module-let slots.
    pub(crate) module_slot_demands: Vec<(usize, String, u128)>,
    /// `(source_id_when_cached, source_name)` for spans inside this unit.
    pub(crate) source_refs: Vec<(SourceId, String)>,
    /// `(raw_id_when_cached, template_canonical_key, template_sig_hash, concrete_type_args)`.
    pub(crate) generic_demands: Vec<(FunctionId, String, u128, Vec<Type>)>,
    /// `(raw_id_when_cached, native_symbol, fn_type_signature)` for native function values.
    pub(crate) native_demands: Vec<(FunctionId, String, Type)>,
    /// `(raw_id_when_cached, import_name, declared_signature, capability, fn_type_signature)`.
    pub(crate) import_demands: Vec<(FunctionId, String, FunctionSignature, String, Type)>,
    pub(crate) side_effects: FunctionSideEffects,
}

/// Reusable, serializable cache of relocatable per-function MIR units across incremental builds.
#[derive(Clone, Default)]
pub struct FunctionUnitCache {
    pub(crate) units: HashMap<u128, CachedMirUnit>,
}

impl FunctionUnitCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.units.len()
    }

    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    pub fn clear(&mut self) {
        self.units.clear();
    }

    /// Serializes this cache into a versioned, CRC32-verified binary `.rilsmir` payload.
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        codec::encode_cache(self)
    }

    /// Loads and validates a `.rilsmir` binary payload produced by [`Self::to_bytes`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        codec::decode_cache(bytes)
    }

    pub(crate) fn get(&self, key: u128) -> Option<&CachedMirUnit> {
        self.units.get(&key)
    }

    pub(crate) fn insert(&mut self, key: u128, unit: CachedMirUnit) {
        self.units.insert(key, unit);
    }

    /// Bounds cache size after a build by pruning entries not touched during the build.
    pub(crate) fn prune_if_oversized(&mut self, active_keys: &HashSet<u128>) {
        if self.units.len() > MAX_RETAINED_UNITS {
            self.units.retain(|k, _| active_keys.contains(k));
        }
    }
}

/// Unified pre-compaction function slot holding either a freshly lowered `HirFunction`
/// or a cache-hit `MirFunction`.
pub(crate) enum LoweredFunction {
    Hir(HirFunction),
    CachedMir(MirFunction),
}

impl LoweredFunction {
    pub(crate) fn signature(&self) -> (Vec<Type>, Type) {
        match self {
            Self::Hir(f) => (f.parameter_types.clone(), f.return_type.clone()),
            Self::CachedMir(f) => (f.parameter_types.clone(), f.return_type.clone()),
        }
    }
}
