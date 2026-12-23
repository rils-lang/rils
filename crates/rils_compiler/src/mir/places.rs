//! Evaluate the owner before index expressions and release it after the projection.
use crate::hir::instantiate_nominal_field_type;

use super::*;

impl Builder<'_> {
    pub(super) fn place(
        &mut self,
        local: LocalId,
        path: &[HirProjection],
        span: Span,
    ) -> Result<(MirPlace, Type), CompileError> {
        let mut current_ty = self.local_types[local].clone();
        let mut projections = Vec::with_capacity(path.len());
        let cleanup_depth = self.scope_cleanups.len();
        self.scope_cleanups.push(Vec::new());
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
                    let owner_name =
                        rils_frontend::standard_library::builtin_owner_name(&current_ty);
                    let mut index_reg = self.expression(index)?;
                    if !self.is_open() {
                        self.scope_cleanups.truncate(cleanup_depth);
                        return Ok((MirPlace { local, projections }, Type::Unit));
                    }
                    if matches!(owner_name, Some("HashMap" | "BTreeMap"))
                        && let Type::Named { arguments, .. } = &current_ty
                        && arguments.len() == 2
                    {
                        let expected_key = if arguments[0] == Type::String {
                            Type::str_ref()
                        } else {
                            Type::Reference {
                                mutable: false,
                                inner: Box::new(arguments[0].clone()),
                            }
                        };
                        index_reg = self.coerce_register(index_reg, &expected_key, span);
                    }
                    self.scope_cleanups
                        .last_mut()
                        .expect("place cleanup scope")
                        .push(ScopeCleanup::Register(index_reg));
                    projections.push(MirProjection::Index(index_reg));
                    current_ty = match &current_ty {
                        Type::Array { element, .. } | Type::Slice(element) => (**element).clone(),
                        Type::Named { arguments, .. }
                            if matches!(owner_name, Some("Vec" | "VecDeque"))
                                && !arguments.is_empty() =>
                        {
                            arguments[0].clone()
                        }
                        Type::Named { arguments, .. }
                            if matches!(owner_name, Some("HashMap" | "BTreeMap"))
                                && arguments.len() == 2 =>
                        {
                            arguments[1].clone()
                        }
                        Type::Named { name, .. } if name == "string" => Type::Char,
                        _ => Type::Unit,
                    };
                }
            }
        }
        self.scope_cleanups.truncate(cleanup_depth);
        Ok((MirPlace { local, projections }, current_ty))
    }

    pub(super) fn drop_place_indices(&mut self, place: &MirPlace, span: Span) {
        for projection in place.projections.iter().rev() {
            if let MirProjection::Index(register) = projection {
                self.clean_scope_value(ScopeCleanup::Register(*register), span);
            }
        }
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
        let (place, field_ty) = self.place(local, projections, span)?;
        if !self.is_open() {
            self.scope_cleanups.pop();
            return Ok(());
        }
        let result_ty = match borrow {
            Some(mutable) => Type::Reference {
                mutable,
                inner: Box::new(field_ty),
            },
            None => field_ty,
        };
        let destination = self.result_register(target, result_ty);
        let index_regs: Vec<Register> = place
            .projections
            .iter()
            .filter_map(|p| match p {
                MirProjection::Index(reg) => Some(*reg),
                _ => None,
            })
            .collect();
        let instruction = match borrow {
            Some(mutable) => MirInstruction::BorrowPlace {
                destination,
                place,
                mutable,
            },
            None => MirInstruction::TakePlace { destination, place },
        };
        self.emit(instruction, span);
        for reg in index_regs.into_iter().rev() {
            self.clean_scope_value(ScopeCleanup::Register(reg), span);
        }
        self.clean_scope_value(ScopeCleanup::Local(local), span);
        self.scope_cleanups.pop();
        Ok(())
    }
}
