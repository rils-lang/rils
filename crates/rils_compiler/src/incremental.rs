//! Per-function incremental MIR caching and interface fingerprinting for `rils_compiler`.

use std::collections::{HashMap, HashSet};

use crate::{
    hir::{FunctionId, HirFunction},
    mir::{MirFunction, MirInstruction},
    types::{FunctionSignature, Type},
};

/// Schema version baked into every interface and function cache key.
pub const INCREMENTAL_COMPILER_SCHEMA_VERSION: u32 = 1;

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

/// A cached, pre-compaction lowered `MirFunction` unit together with its owned local
/// closures and symbolic dynamic call demands.
#[derive(Clone)]
pub(crate) struct CachedMirUnit {
    pub(crate) mir_function: MirFunction,
    /// `(raw_id_when_cached, nested_mir_function)` for local functions / closures owned by this unit.
    pub(crate) nested_closures: Vec<(FunctionId, MirFunction)>,
    /// `(raw_id_when_cached, template_id, concrete_type_args)` for generic instantiations called by this unit.
    pub(crate) generic_demands: Vec<(FunctionId, FunctionId, Vec<Type>)>,
    /// `(raw_id_when_cached, native_symbol, fn_type_signature)` for native function values used by this unit.
    pub(crate) native_demands: Vec<(FunctionId, &'static str, Type)>,
    /// `(raw_id_when_cached, import_name, declared_signature, capability, fn_type_signature)` for host import values.
    pub(crate) import_demands: Vec<(FunctionId, String, FunctionSignature, String, Type)>,
    pub(crate) side_effects: FunctionSideEffects,
}

/// Reusable in-memory cache of compiled per-function MIR units across incremental builds.
#[derive(Clone, Default)]
pub struct FunctionUnitCache {
    units: HashMap<u128, CachedMirUnit>,
    last_interface_hash: Option<u128>,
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
        self.last_interface_hash = None;
    }

    pub(crate) fn begin_build(&mut self, interface_hash: u128) {
        if self.last_interface_hash != Some(interface_hash) {
            // Keep memory bounded when project interface changes.
            self.units.clear();
            self.last_interface_hash = Some(interface_hash);
        }
    }

    pub(crate) fn get(&self, key: u128) -> Option<&CachedMirUnit> {
        self.units.get(&key)
    }

    pub(crate) fn insert(&mut self, key: u128, unit: CachedMirUnit) {
        self.units.insert(key, unit);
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
            Self::Hir(function) => (
                function.parameter_types.clone(),
                function.return_type.clone(),
            ),
            Self::CachedMir(function) => (
                function.parameter_types.clone(),
                function.return_type.clone(),
            ),
        }
    }
}

/// Collects every `FunctionId` referenced by instructions inside `function`.
pub(crate) fn collect_mir_function_ids(function: &MirFunction, out: &mut HashSet<FunctionId>) {
    for block in &function.blocks {
        for item in &block.instructions {
            match &item.instruction {
                MirInstruction::Call { function, .. }
                | MirInstruction::LoadFunction { function, .. }
                | MirInstruction::BindMethod { function, .. }
                | MirInstruction::CreateClosure { function, .. } => {
                    out.insert(*function);
                }
                _ => {}
            }
        }
    }
}

/// Remaps every `FunctionId` referenced by instructions inside `function` using `remap`.
/// IDs absent from `remap` are left unchanged (used for partial local relocations).
pub(crate) fn remap_mir_function_ids_partial(
    function: &mut MirFunction,
    remap: &HashMap<FunctionId, FunctionId>,
) {
    if remap.is_empty() {
        return;
    }
    for block in &mut function.blocks {
        for item in &mut block.instructions {
            match &mut item.instruction {
                MirInstruction::Call { function, .. }
                | MirInstruction::LoadFunction { function, .. }
                | MirInstruction::BindMethod { function, .. }
                | MirInstruction::CreateClosure { function, .. } => {
                    if let Some(&mapped) = remap.get(function) {
                        *function = mapped;
                    }
                }
                _ => {}
            }
        }
    }
}

/// Remaps every `FunctionId` in `function` through a dense compaction table, failing if any
/// referenced ID is missing.
pub(crate) fn remap_mir_function_ids_strict(
    function: &mut MirFunction,
    remap: &HashMap<FunctionId, FunctionId>,
) -> Result<(), crate::bytecode::CompileError> {
    for block in &mut function.blocks {
        for item in &mut block.instructions {
            match &mut item.instruction {
                MirInstruction::Call { function, .. }
                | MirInstruction::LoadFunction { function, .. }
                | MirInstruction::BindMethod { function, .. }
                | MirInstruction::CreateClosure { function, .. } => {
                    *function = *remap.get(function).ok_or_else(|| {
                        crate::bytecode::CompileError::unsupported(
                            "generic function requires concrete type arguments",
                            item.span,
                        )
                    })?;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Maps dense compacted `FunctionId`s back to their pre-compaction raw IDs before caching.
pub(crate) fn uncompact_mir_function_ids(function: &mut MirFunction, dense_to_raw: &[FunctionId]) {
    for block in &mut function.blocks {
        for item in &mut block.instructions {
            match &mut item.instruction {
                MirInstruction::Call { function, .. }
                | MirInstruction::LoadFunction { function, .. }
                | MirInstruction::BindMethod { function, .. }
                | MirInstruction::CreateClosure { function, .. } => {
                    *function = dense_to_raw[*function];
                }
                _ => {}
            }
        }
    }
}
