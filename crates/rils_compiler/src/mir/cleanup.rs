//! Release lexical values on normal exits and loop control-flow edges.

use super::*;

#[derive(Clone, Copy)]
pub(super) enum ScopeCleanup {
    Local(LocalId),
    Register(Register),
}

impl Builder<'_> {
    fn is_trivial_copy_scalar(ty: &Type) -> bool {
        matches!(
            ty,
            Type::Bool | Type::Char | Type::Integer(_) | Type::Float(_)
        )
    }

    fn local_needs_drop(&self, local: LocalId) -> bool {
        if self.captured_locals.get(local).copied().unwrap_or(false)
            || self.module_aliases.contains_key(&local)
        {
            return true;
        }
        match self.local_types.get(local) {
            Some(Type::Unit) => false,
            Some(ty) => !Self::is_trivial_copy_scalar(ty),
            None => true,
        }
    }

    fn register_needs_drop(&self, register: Register) -> bool {
        match self.register_types.get(register) {
            Some(ty) => !Self::is_trivial_copy_scalar(ty),
            None => true,
        }
    }

    pub(super) fn clean_scope_value(&mut self, cleanup: ScopeCleanup, span: Span) {
        match cleanup {
            ScopeCleanup::Local(local) => {
                if self.local_needs_drop(local) {
                    self.emit(MirInstruction::DropLocal { local }, span);
                }
            }
            ScopeCleanup::Register(register) => {
                if self.register_needs_drop(register) {
                    self.emit(MirInstruction::DropRegister { register }, span);
                }
            }
        }
    }

    pub(super) fn clean_exiting_scopes(&mut self, depth: usize, span: Span) {
        let cleanups = self.scope_cleanups[depth..]
            .iter()
            .rev()
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        for cleanup in cleanups {
            self.clean_scope_value(cleanup, span);
        }
    }
}
