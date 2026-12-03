//! Evaluate the owner before index expressions and release it after the projection.
use crate::hir::instantiate_nominal_field_type;

use super::*;

impl Builder<'_> {
    pub(super) fn place(
        &mut self,
        local: LocalId,
        path: &[HirProjection],
    ) -> Result<(MirPlace, Type), CompileError> {
        let mut current_ty = self.local_types[local].clone();
        let mut projections = Vec::with_capacity(path.len());
        for projection in path {
            if matches!(projection, HirProjection::Deref) {
                if let Type::Reference { inner, .. } = current_ty {
                    current_ty = *inner;
                }
                projections.push(MirProjection::Deref);
                continue;
            }
            while let Type::Reference { inner, .. } = current_ty {
                current_ty = *inner;
            }
            match projection {
                HirProjection::Deref => unreachable!(),
                HirProjection::Field { name, field_type } => {
                    projections.push(MirProjection::Field(name.clone()));
                    current_ty = field_type.clone();
                }
                HirProjection::RecordField { type_id, index } => {
                    projections.push(MirProjection::RecordField {
                        type_id: *type_id,
                        index: *index,
                    });
                    current_ty = instantiate_nominal_field_type(
                        self.types,
                        *type_id,
                        None,
                        None,
                        *index,
                        &current_ty,
                    );
                }
                HirProjection::TupleField(index) => {
                    projections.push(MirProjection::TupleField(*index));
                    current_ty = match &current_ty {
                        Type::Tuple(elements) => {
                            elements.get(*index).cloned().unwrap_or(Type::Unit)
                        }
                        _ => Type::Unit,
                    };
                }
                HirProjection::Index(index) => {
                    let index_reg = self.expression(index)?;
                    projections.push(MirProjection::Index(index_reg));
                    current_ty = match &current_ty {
                        Type::Array { element, .. } | Type::Slice(element) => (**element).clone(),
                        Type::Named { name, arguments }
                            if matches!(
                                rils_frontend::standard_library::builtin_owner_name(&Type::Named {
                                    name: name.clone(),
                                    arguments: arguments.clone(),
                                }),
                                Some("Vec" | "VecDeque")
                            ) && !arguments.is_empty() =>
                        {
                            arguments[0].clone()
                        }
                        Type::Named { name, .. } if name == "string" => Type::Char,
                        _ => Type::Unit,
                    };
                }
            }
        }
        Ok((MirPlace { local, projections }, current_ty))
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
        let owner_ty = self.register_types[source].clone();
        let local = self.alloc_local(false, owner_ty);
        self.emit(
            MirInstruction::InitLocal {
                local,
                source,
                module_slot: None,
            },
            span,
        );
        // An index expression may break or continue out of the enclosing loop.
        self.scope_cleanups.push(vec![ScopeCleanup::Local(local)]);
        let (place, field_ty) = self.place(local, projections)?;
        let result_ty = match borrow {
            Some(mutable) => Type::Reference {
                mutable,
                inner: Box::new(field_ty),
            },
            None => field_ty,
        };
        let destination = self.result_register(target, result_ty);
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
