//! Collection and relocation of `FunctionId`, `TypeId`, `module_slot`, and `SourceId`
//! inside cached `MirFunction` units.

use std::collections::{HashMap, HashSet};

use crate::{
    hir::{FunctionId, TypeId},
    mir::{MirFunction, MirInstruction, MirPlace, MirProjection},
    source::SourceId,
};

/// Collects every `FunctionId` referenced by instructions inside `function`.
pub(crate) fn collect_mir_function_ids(function: &MirFunction, out: &mut HashSet<FunctionId>) {
    for block in &function.blocks {
        for spanned in &block.instructions {
            match &spanned.instruction {
                MirInstruction::LoadFunction { function: id, .. }
                | MirInstruction::BindMethod { function: id, .. }
                | MirInstruction::CreateClosure { function: id, .. }
                | MirInstruction::Call { function: id, .. } => {
                    out.insert(*id);
                }
                _ => {}
            }
        }
    }
}

/// Collects every `TypeId` referenced by instructions and projections inside `function`.
pub(crate) fn collect_mir_type_ids(function: &MirFunction, out: &mut HashSet<TypeId>) {
    for block in &function.blocks {
        for spanned in &block.instructions {
            match &spanned.instruction {
                MirInstruction::TakePlace { place, .. }
                | MirInstruction::BorrowPlace { place, .. }
                | MirInstruction::StorePlace { place, .. } => {
                    collect_place_type_ids(place, out);
                }
                MirInstruction::ConstructRecord { type_id, .. }
                | MirInstruction::ConstructTupleVariant { type_id, .. }
                | MirInstruction::ConstructUnitVariant { type_id, .. }
                | MirInstruction::ReadTag { type_id, .. }
                | MirInstruction::ProjectField { type_id, .. } => {
                    out.insert(*type_id);
                }
                _ => {}
            }
        }
    }
}

fn collect_place_type_ids(place: &MirPlace, out: &mut HashSet<TypeId>) {
    for projection in &place.projections {
        if let MirProjection::RecordField { type_id, .. } = projection {
            out.insert(*type_id);
        }
    }
}

/// Collects every `module_slot` index referenced by instructions inside `function`.
pub(crate) fn collect_mir_module_slots(function: &MirFunction, out: &mut HashSet<usize>) {
    for block in &function.blocks {
        for spanned in &block.instructions {
            match &spanned.instruction {
                MirInstruction::BindModuleLocal { slot, .. } => {
                    out.insert(*slot);
                }
                MirInstruction::InitLocal {
                    module_slot: Some(slot),
                    ..
                } => {
                    out.insert(*slot);
                }
                _ => {}
            }
        }
    }
}

/// Collects every `SourceId` appearing in spans inside `function`.
pub(crate) fn collect_mir_source_ids(function: &MirFunction, out: &mut HashSet<SourceId>) {
    out.insert(function.span.source);
    for block in &function.blocks {
        for spanned in &block.instructions {
            out.insert(spanned.span.source);
        }
        if let Some(term) = &block.terminator {
            out.insert(term.span.source);
        }
    }
}

/// Relocates `FunctionId`, `TypeId`, `module_slot`, and `SourceId` across `function` in place.
pub(crate) fn relocate_mir_function(
    function: &mut MirFunction,
    fn_remap: &HashMap<FunctionId, FunctionId>,
    type_remap: &HashMap<TypeId, TypeId>,
    slot_remap: &HashMap<usize, usize>,
    source_remap: &HashMap<SourceId, SourceId>,
) {
    if fn_remap.is_empty()
        && type_remap.is_empty()
        && slot_remap.is_empty()
        && source_remap.is_empty()
    {
        return;
    }
    if let Some(&new_src) = source_remap.get(&function.span.source) {
        function.span.source = new_src;
    }
    for block in &mut function.blocks {
        for spanned in &mut block.instructions {
            if let Some(&new_src) = source_remap.get(&spanned.span.source) {
                spanned.span.source = new_src;
            }
            match &mut spanned.instruction {
                MirInstruction::LoadFunction { function: id, .. }
                | MirInstruction::BindMethod { function: id, .. }
                | MirInstruction::CreateClosure { function: id, .. }
                | MirInstruction::Call { function: id, .. } => {
                    if let Some(&mapped) = fn_remap.get(id) {
                        *id = mapped;
                    }
                }
                MirInstruction::TakePlace { place, .. }
                | MirInstruction::BorrowPlace { place, .. }
                | MirInstruction::StorePlace { place, .. } => {
                    for projection in &mut place.projections {
                        if let MirProjection::RecordField { type_id, .. } = projection
                            && let Some(&mapped) = type_remap.get(type_id)
                        {
                            *type_id = mapped;
                        }
                    }
                }
                MirInstruction::ConstructRecord { type_id, .. }
                | MirInstruction::ConstructTupleVariant { type_id, .. }
                | MirInstruction::ConstructUnitVariant { type_id, .. }
                | MirInstruction::ReadTag { type_id, .. }
                | MirInstruction::ProjectField { type_id, .. } => {
                    if let Some(&mapped) = type_remap.get(type_id) {
                        *type_id = mapped;
                    }
                }
                MirInstruction::BindModuleLocal { slot, .. } => {
                    if let Some(&mapped) = slot_remap.get(slot) {
                        *slot = mapped;
                    }
                }
                MirInstruction::InitLocal {
                    module_slot: Some(slot),
                    ..
                } => {
                    if let Some(&mapped) = slot_remap.get(slot) {
                        *slot = mapped;
                    }
                }
                _ => {}
            }
        }
        if let Some(term) = &mut block.terminator
            && let Some(&new_src) = source_remap.get(&term.span.source)
        {
            term.span.source = new_src;
        }
    }
}

/// Remaps every `FunctionId` inside `function` through `indices`, returning an error on
/// missing target IDs (used during final compaction).
pub(crate) fn remap_mir_function_ids_strict(
    function: &mut MirFunction,
    indices: &HashMap<FunctionId, FunctionId>,
) -> Result<(), crate::CompileError> {
    let remap =
        |id: &mut FunctionId, span: crate::source::Span| -> Result<(), crate::CompileError> {
            *id = *indices.get(id).ok_or_else(|| {
                crate::CompileError::new("function table entry is missing after lowering", span)
            })?;
            Ok(())
        };
    for block in &mut function.blocks {
        for spanned in &mut block.instructions {
            match &mut spanned.instruction {
                MirInstruction::LoadFunction { function: id, .. }
                | MirInstruction::BindMethod { function: id, .. }
                | MirInstruction::CreateClosure { function: id, .. }
                | MirInstruction::Call { function: id, .. } => {
                    remap(id, spanned.span)?;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Remaps compacted `FunctionId`s inside `function` back to raw pre-compaction IDs using
/// `compacted_to_raw`.
pub(crate) fn uncompact_mir_function_ids(
    function: &mut MirFunction,
    compacted_to_raw: &[FunctionId],
) {
    for block in &mut function.blocks {
        for spanned in &mut block.instructions {
            match &mut spanned.instruction {
                MirInstruction::LoadFunction { function: id, .. }
                | MirInstruction::BindMethod { function: id, .. }
                | MirInstruction::CreateClosure { function: id, .. }
                | MirInstruction::Call { function: id, .. } => {
                    if let Some(&raw) = compacted_to_raw.get(*id) {
                        *id = raw;
                    }
                }
                _ => {}
            }
        }
    }
}
