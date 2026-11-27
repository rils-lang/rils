//! Lower block and branch results into their consumer's register.

use super::*;

#[derive(Clone, Copy)]
pub(super) enum ResultTarget {
    Register(Register),
    Unused(usize),
}

impl Builder<'_> {
    pub(super) fn result_register(&mut self, target: ResultTarget) -> Register {
        match target {
            ResultTarget::Register(register) => register,
            ResultTarget::Unused(index) => {
                if let Some(register) = self.unused_results[index] {
                    return register;
                }
                let register = self.register();
                self.unused_results[index] = Some(register);
                register
            }
        }
    }

    pub(super) fn write_constant(&mut self, target: ResultTarget, value: &HirLiteral, span: Span) {
        if let ResultTarget::Register(destination) = target
            && self.is_open()
        {
            let constant = self.constants.len();
            self.constants.push(value.clone());
            self.emit(
                MirInstruction::LoadConstant {
                    destination,
                    constant,
                },
                span,
            );
        }
    }

    pub(super) fn unused_result(
        &mut self,
        lower: impl FnOnce(&mut Self, ResultTarget) -> Result<(), CompileError>,
    ) -> Result<Option<Register>, CompileError> {
        // Branches share a temporary only if an instruction needs a destination.
        // The consumer releases it at the language's lexical boundary.
        let target = ResultTarget::Unused(self.unused_results.len());
        self.unused_results.push(None);
        let result = lower(self, target);
        let temporary = self.unused_results.pop().expect("active result target");
        result.map(|()| temporary)
    }

    pub(super) fn discard_result(
        &mut self,
        span: Span,
        lower: impl FnOnce(&mut Self, ResultTarget) -> Result<(), CompileError>,
    ) -> Result<(), CompileError> {
        if let Some(register) = self.unused_result(lower)? {
            self.clean_scope_value(ScopeCleanup::Register(register), span);
        }
        Ok(())
    }
}
