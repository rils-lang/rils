//! Validate local bindings and nominal pattern targets and declaration-order field slots.
use super::*;
use crate::ast::EnumVariant;

impl RuntimeType {
    /// Only a verified standard declaration may use a native payload projection.
    pub(in crate::image) fn native_pattern_branch(
        types: &[Self],
        owner: usize,
        index: usize,
    ) -> Option<rils_builtins::SumBranch> {
        let Self::Enum(decl) = types.get(owner)? else {
            return None;
        };
        rils_frontend::standard_library::BuiltinEnumDeclaration::named(&decl.name)?
            .native_branch(index)
    }
}

impl BytecodeModule {
    pub(super) fn pattern_valid(
        &self,
        pattern: &HirPattern,
        local_valid: &impl Fn(usize) -> bool,
    ) -> bool {
        match pattern {
            HirPattern::Binding(index) => local_valid(*index),
            HirPattern::Variant { id, fields } => {
                let Some(RuntimeType::Enum(decl)) = self.types.get(id.owner) else {
                    return false;
                };
                if id.native != RuntimeType::native_pattern_branch(&self.types, id.owner, id.index)
                {
                    return false;
                }
                match (decl.variants.get(id.index), fields) {
                    (Some(EnumVariant::Unit { .. }), None) => true,
                    (
                        Some(EnumVariant::Tuple {
                            fields: declared, ..
                        }),
                        Some(children),
                    ) => {
                        declared.len() == children.len()
                            && children
                                .iter()
                                .all(|child| self.pattern_valid(child, local_valid))
                    }
                    _ => false,
                }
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
