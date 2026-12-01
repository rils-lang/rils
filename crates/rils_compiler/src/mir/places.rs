//! Evaluate the owner before index expressions and release it after the projection.
use super::*;

impl Builder<'_> {
    pub(super) fn place(
        &mut self,
        local: LocalId,
        path: &[HirProjection],
    ) -> Result<MirPlace, CompileError> {
        let mut projections = Vec::with_capacity(path.len());
        for projection in path {
            projections.push(match projection {
                HirProjection::Field(field) => MirProjection::Field(field.clone()),
                HirProjection::RecordField { type_id, index } => MirProjection::RecordField {
                    type_id: *type_id,
                    index: *index,
                },
                HirProjection::Index(index) => MirProjection::Index(self.expression(index)?),
            });
        }
        Ok(MirPlace { local, projections })
    }

    pub(super) fn project_temporary(
        &mut self,
        owner: &HirExpression,
        projections: &[HirProjection],
        borrow: Option<bool>,
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        let source = self.expression(owner)?;
        let local = self.local_count;
        self.local_count += 1;
        self.emit(
            MirInstruction::InitLocal {
                local,
                source,
                type_annotation: None,
                module_slot: None,
            },
            span,
        );
        // An index expression may break or continue out of the enclosing loop.
        self.scope_cleanups.push(vec![ScopeCleanup::Local(local)]);
        let place = self.place(local, projections)?;
        let destination = self.result_register(target);
        let instruction = match borrow {
            Some(mutable) => MirInstruction::BorrowPlace {
                destination,
                place,
                mutable,
            },
            None => MirInstruction::TakePlace { destination, place },
        };
        self.emit(instruction, span);
        self.clean_scope_value(ScopeCleanup::Local(local), span);
        self.scope_cleanups.pop();
        Ok(())
    }
}
