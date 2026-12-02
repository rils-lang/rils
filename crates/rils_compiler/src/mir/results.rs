//! Lower block and branch results into their consumer's typed register.

use super::*;

#[derive(Clone, Copy)]
pub(super) enum ResultTarget {
    Register(Register),
    Unused(usize),
}

impl Builder<'_> {
    pub(super) fn result_register(&mut self, target: ResultTarget, ty: Type) -> Register {
        match target {
            ResultTarget::Register(register) => {
                if self.register_types[register] == Type::Unknown && ty.is_concrete_type() {
                    self.register_types[register] = ty;
                }
                register
            }
            ResultTarget::Unused(index) => {
                if let Some(&(register, _)) = self.unused_results[index]
                    .iter()
                    .find(|(_, existing)| existing == &ty)
                {
                    return register;
                }
                let register = self.register_typed(ty.clone());
                self.unused_results[index].push((register, ty));
                register
            }
        }
    }

    pub(super) fn write_constant(&mut self, target: ResultTarget, value: &HirLiteral, span: Span) {
        if let ResultTarget::Register(destination) = target
            && self.is_open()
        {
            if self.register_types[destination] == Type::Unknown {
                self.register_types[destination] = value.ty();
            }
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
    ) -> Result<Vec<Register>, CompileError> {
        let target = ResultTarget::Unused(self.unused_results.len());
        self.unused_results.push(Vec::new());
        let result = lower(self, target);
        let temporaries = self.unused_results.pop().expect("active result target");
        result.map(|()| {
            temporaries
                .into_iter()
                .map(|(register, _)| register)
                .collect()
        })
    }

    pub(super) fn discard_result(
        &mut self,
        span: Span,
        lower: impl FnOnce(&mut Self, ResultTarget) -> Result<(), CompileError>,
    ) -> Result<(), CompileError> {
        for register in self.unused_result(lower)?.into_iter().rev() {
            self.clean_scope_value(ScopeCleanup::Register(register), span);
        }
        Ok(())
    }
}
