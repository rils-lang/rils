//! Validate shared storage before the VM links frame locals to it.
use super::*;

pub(super) fn declarations(
    entry: &BytecodeFunction,
    data: &[rils_frontend::constant_data::DataSlot],
) -> Result<HashMap<usize, bool>, BytecodeError> {
    let mut slots = HashMap::new();
    for (slot, item) in data.iter().enumerate() {
        if (item.constant && item.mutable)
            || !rils_frontend::constant_data::supports_type(&item.ty)
            || !item.value.matches_type(&item.ty)
        {
            return Err(BytecodeError::new(
                "invalid static data declaration",
                Span::default(),
            ));
        }
        slots.insert(slot, item.mutable);
    }
    let mut locals = HashSet::new();
    for op in &entry.instructions {
        if let Instruction::InitLocal {
            module_slot: Some(slot),
            local,
            ..
        } = op.instruction
        {
            let Some(&mutable) = entry.local_mutability.get(local) else {
                return Err(BytecodeError::new("invalid module binding local", op.span));
            };
            if slot >= entry.local_count.saturating_add(data.len())
                || slots.insert(slot, mutable).is_some()
                || !locals.insert(local)
            {
                return Err(BytecodeError::new(
                    "invalid module slot declaration",
                    op.span,
                ));
            }
        }
    }
    Ok(slots)
}

/// A frame alias can only be attached to one declared slot. Local initialization,
/// lexical cleanup and pattern binding must never replace that slot's contents.
pub(super) fn reserved_locals(
    function: &BytecodeFunction,
    slots: &HashMap<usize, bool>,
) -> Result<HashSet<usize>, BytecodeError> {
    if slots.is_empty() {
        return Ok(HashSet::new());
    }
    let mut locals = HashMap::new();
    for op in &function.instructions {
        let (local, slot) = match op.instruction {
            Instruction::BindModuleLocal { local, slot }
            | Instruction::InitLocal {
                local,
                module_slot: Some(slot),
                ..
            } => (local, slot),
            _ => continue,
        };
        if locals
            .insert(local, slot)
            .is_some_and(|previous| previous != slot)
        {
            return Err(BytecodeError::new(
                "conflicting module bindings for frame local",
                op.span,
            ));
        }
    }
    Ok(locals.into_keys().collect())
}
