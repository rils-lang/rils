//! Validate local bindings and declaration-order record pattern slots.
use super::*;
use crate::ast::EnumVariant;

impl BytecodeModule {
    pub(super) fn pattern_valid(
        &self,
        pattern: &HirPattern,
        local_valid: &impl Fn(usize) -> bool,
    ) -> bool {
        match pattern {
            HirPattern::Binding(index) => local_valid(*index),
            HirPattern::TupleVariant { fields, .. } => {
                fields.iter().all(|p| self.pattern_valid(p, local_valid))
            }
            HirPattern::Record {
                owner,
                variant,
                fields,
            } => {
                let count = match (self.types.get(*owner), variant) {
                    (Some(RuntimeType::Struct(decl)), None) if !decl.opaque_native => {
                        decl.fields.len()
                    }
                    (Some(RuntimeType::Enum(decl)), Some(index)) => match decl.variants.get(*index)
                    {
                        Some(EnumVariant::Record { fields, .. }) => fields.len(),
                        _ => return false,
                    },
                    _ => return false,
                };
                if fields.len() != count {
                    return false;
                }
                let mut seen = vec![false; count];
                fields.iter().all(|(index, child)| {
                    *index < count
                        && !std::mem::replace(&mut seen[*index], true)
                        && self.pattern_valid(child, local_valid)
                })
            }
            _ => true,
        }
    }
}
