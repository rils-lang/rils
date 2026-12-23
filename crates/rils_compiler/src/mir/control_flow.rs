use super::*;

impl Builder<'_> {
    pub(super) fn logical_expression(
        &mut self,
        left: &HirExpression,
        operator: LogicalOp,
        right: &HirExpression,
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        let result = self.result_register(target, Type::Bool);
        self.expression_into(left, ResultTarget::Register(result))?;
        let right_block = self.block();
        let exit_block = self.block();
        let (then_block, else_block) = match operator {
            LogicalOp::And => (right_block, exit_block),
            LogicalOp::Or => (exit_block, right_block),
        };
        self.terminate(
            MirTerminator::Branch {
                condition: result,
                then_block,
                else_block,
            },
            span,
        );
        self.current = right_block;
        self.expression_into(right, ResultTarget::Register(result))?;
        self.terminate(MirTerminator::Goto(exit_block), span);
        self.current = exit_block;
        Ok(())
    }

    pub(super) fn if_expression(
        &mut self,
        condition: &HirExpression,
        then_branch: &[HirStatement],
        else_branch: Option<&HirExpression>,
        result_type: &Type,
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        self.hint_target_type(target, result_type);
        let condition = self.expression(condition)?;
        let then_block = self.block();
        let else_block = self.block();
        let join_block = self.block();
        self.terminate(
            MirTerminator::Branch {
                condition,
                then_block,
                else_block,
            },
            span,
        );

        self.current = then_block;
        self.statements(then_branch, target, span)?;
        self.terminate(MirTerminator::Goto(join_block), span);

        self.current = else_block;
        self.optional_expression_into(else_branch, target, span)?;
        self.terminate(MirTerminator::Goto(join_block), span);

        self.current = join_block;
        Ok(())
    }

    // A value-producing loop joins normal exhaustion (unit) and any break value.
    fn loop_exit(&mut self, normal_exit: BlockId, target: ResultTarget, span: Span) -> BlockId {
        if let ResultTarget::Register(reg) = target {
            if self.register_types[reg] == Type::Unit {
                self.current = normal_exit;
                self.write_constant(target, &HirLiteral::Unit, span);
                let exit = self.block();
                self.terminate(MirTerminator::Goto(exit), span);
                exit
            } else {
                normal_exit
            }
        } else {
            normal_exit
        }
    }

    pub(super) fn while_statement(
        &mut self,
        condition: &HirExpression,
        body: &[HirStatement],
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        let condition_block = self.block();
        let body_block = self.block();
        let normal_exit = self.block();
        self.terminate(MirTerminator::Goto(condition_block), span);

        self.current = condition_block;
        let condition = self.expression(condition)?;
        self.terminate(
            MirTerminator::Branch {
                condition,
                then_block: body_block,
                else_block: normal_exit,
            },
            span,
        );

        let exit_block = self.loop_exit(normal_exit, target, span);
        self.loops.push(LoopContext {
            continue_block: condition_block,
            break_block: exit_block,
            result: target,
            cleanup_depth: self.scope_cleanups.len(),
        });
        self.current = body_block;
        self.discard_result(span, |builder, target| {
            builder.statements(body, target, span)
        })?;
        if self.is_open() {
            self.terminate(MirTerminator::Goto(condition_block), span);
        }
        self.loops.pop();
        self.current = exit_block;
        Ok(())
    }

    pub(super) fn for_statement(
        &mut self,
        binding: LocalId,
        iterable: &HirExpression,
        iterator_type: &Type,
        body: &[HirStatement],
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        if let HirExpression::Range {
            start,
            end,
            span: range_span,
        } = iterable
            && let Type::Integer(int_ty) = self.local_types[binding]
        {
            let start_reg = self.expression(start)?;
            let end_reg = self.expression(end)?;
            if self.register_types[start_reg] == Type::Integer(int_ty)
                && self.register_types[end_reg] == Type::Integer(int_ty)
            {
                return self
                    .for_integer_range(binding, int_ty, start_reg, end_reg, body, span, target);
            }
            let range_reg = self.register_typed(Type::Named {
                name: "Range".into(),
                arguments: vec![Type::Integer(int_ty)],
            });
            self.emit(
                MirInstruction::BuildRange {
                    destination: range_reg,
                    start: start_reg,
                    end: end_reg,
                },
                *range_span,
            );
            return self.for_iterator_register(
                binding,
                range_reg,
                iterator_type,
                body,
                span,
                target,
            );
        }

        let iterable = self.expression(iterable)?;
        self.for_iterator_register(binding, iterable, iterator_type, body, span, target)
    }

    fn for_iterator_register(
        &mut self,
        binding: LocalId,
        iterable: Register,
        iterator_type: &Type,
        body: &[HirStatement],
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        let iterator = self.register_typed(iterator_type.clone());
        self.emit(
            MirInstruction::IntoIterator {
                destination: iterator,
                source: iterable,
            },
            span,
        );

        let next_block = self.block();
        let body_block = self.block();
        let normal_exit = self.block();
        let item = self.register_typed(self.local_types[binding].clone());
        self.terminate(MirTerminator::Goto(next_block), span);

        self.current = next_block;
        self.terminate(
            MirTerminator::IteratorNext {
                iterator,
                destination: item,
                some_block: body_block,
                none_block: normal_exit,
            },
            span,
        );

        let exit_block = self.loop_exit(normal_exit, target, span);
        self.loops.push(LoopContext {
            continue_block: next_block,
            break_block: exit_block,
            result: target,
            cleanup_depth: self.scope_cleanups.len(),
        });
        self.current = body_block;
        self.emit(
            MirInstruction::InitLocal {
                module_slot: None,
                local: binding,
                source: item,
            },
            span,
        );
        self.discard_result(span, |builder, target| {
            builder.statements(body, target, span)
        })?;
        if self.is_open() {
            self.terminate(MirTerminator::Goto(next_block), span);
        }
        self.loops.pop();
        self.current = exit_block;
        self.clean_scope_value(ScopeCleanup::Local(binding), span);
        self.clean_scope_value(ScopeCleanup::Register(iterator), span);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn for_integer_range(
        &mut self,
        binding: LocalId,
        int_ty: crate::types::IntegerType,
        start_reg: Register,
        end_reg: Register,
        body: &[HirStatement],
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        let int_type = Type::Integer(int_ty);
        let cur_local = self.alloc_local(true, int_type.clone());
        let end_local = self.alloc_local(false, int_type.clone());
        self.emit(
            MirInstruction::InitLocal {
                module_slot: None,
                local: cur_local,
                source: start_reg,
            },
            span,
        );
        self.emit(
            MirInstruction::InitLocal {
                module_slot: None,
                local: end_local,
                source: end_reg,
            },
            span,
        );

        let cond_block = self.block();
        let body_block = self.block();
        let normal_exit = self.block();
        self.terminate(MirTerminator::Goto(cond_block), span);

        self.current = cond_block;
        let cur_val = self.register_typed(int_type.clone());
        self.emit(
            MirInstruction::TakeLocal {
                destination: cur_val,
                local: cur_local,
            },
            span,
        );
        let end_val = self.register_typed(int_type.clone());
        self.emit(
            MirInstruction::TakeLocal {
                destination: end_val,
                local: end_local,
            },
            span,
        );
        let cond = self.register_typed(Type::Bool);
        self.emit(
            MirInstruction::IntegerBinary {
                destination: cond,
                left: cur_val,
                operator: crate::ast::BinaryOp::Less,
                right: end_val,
                integer: int_ty,
            },
            span,
        );
        self.terminate(
            MirTerminator::Branch {
                condition: cond,
                then_block: body_block,
                else_block: normal_exit,
            },
            span,
        );

        let exit_block = self.loop_exit(normal_exit, target, span);
        self.loops.push(LoopContext {
            continue_block: cond_block,
            break_block: exit_block,
            result: target,
            cleanup_depth: self.scope_cleanups.len(),
        });

        self.current = body_block;
        let item_val = self.register_typed(int_type.clone());
        self.emit(
            MirInstruction::TakeLocal {
                destination: item_val,
                local: cur_local,
            },
            span,
        );
        self.emit(
            MirInstruction::InitLocal {
                module_slot: None,
                local: binding,
                source: item_val,
            },
            span,
        );
        // Advance `cur_local` before executing the body so `continue` moves to the next value.
        // Overflow is impossible because `cur_local < end_local <= int_ty::MAX`.
        let one_reg = self.register_typed(int_type.clone());
        let one_const = self.constants.len();
        self.constants.push(integer_one(int_ty));
        self.emit(
            MirInstruction::LoadConstant {
                destination: one_reg,
                constant: one_const,
            },
            span,
        );
        let cur_for_inc = self.register_typed(int_type.clone());
        self.emit(
            MirInstruction::TakeLocal {
                destination: cur_for_inc,
                local: cur_local,
            },
            span,
        );
        let next_cur = self.register_typed(int_type);
        self.emit(
            MirInstruction::IntegerBinary {
                destination: next_cur,
                left: cur_for_inc,
                operator: crate::ast::BinaryOp::Add,
                right: one_reg,
                integer: int_ty,
            },
            span,
        );
        self.emit(
            MirInstruction::StoreLocal {
                local: cur_local,
                source: next_cur,
            },
            span,
        );

        self.discard_result(span, |builder, target| {
            builder.statements(body, target, span)
        })?;
        if self.is_open() {
            self.terminate(MirTerminator::Goto(cond_block), span);
        }
        self.loops.pop();
        self.current = exit_block;
        self.clean_scope_value(ScopeCleanup::Local(binding), span);
        Ok(())
    }

    pub(super) fn loop_statement(
        &mut self,
        body: &[HirStatement],
        result_type: &Type,
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        self.hint_target_type(target, result_type);
        let body_block = self.block();
        let exit_block = self.block();
        self.terminate(MirTerminator::Goto(body_block), span);
        self.loops.push(LoopContext {
            continue_block: body_block,
            break_block: exit_block,
            result: target,
            cleanup_depth: self.scope_cleanups.len(),
        });
        self.current = body_block;
        self.discard_result(span, |builder, target| {
            builder.statements(body, target, span)
        })?;
        if self.is_open() {
            self.terminate(MirTerminator::Goto(body_block), span);
        }
        self.loops.pop();
        self.current = exit_block;
        Ok(())
    }
}

fn integer_one(int_ty: crate::types::IntegerType) -> HirLiteral {
    use crate::types::IntegerType;
    match int_ty {
        IntegerType::I8 => HirLiteral::I8(1),
        IntegerType::I16 => HirLiteral::I16(1),
        IntegerType::I32 => HirLiteral::I32(1),
        IntegerType::I64 => HirLiteral::I64(1),
        IntegerType::I128 => HirLiteral::I128(1),
        IntegerType::Isize => HirLiteral::Isize(1),
        IntegerType::U8 => HirLiteral::U8(1),
        IntegerType::U16 => HirLiteral::U16(1),
        IntegerType::U32 => HirLiteral::U32(1),
        IntegerType::U64 => HirLiteral::U64(1),
        IntegerType::U128 => HirLiteral::U128(1),
        IntegerType::Usize => HirLiteral::Usize(1),
    }
}
