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
        let result = self.result_register(target);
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

    pub(super) fn match_expression(
        &mut self,
        value: &HirExpression,
        arms: &[HirMatchArm],
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        let value = self.expression(value)?;
        self.scope_cleanups
            .push(vec![ScopeCleanup::Register(value)]);
        let join_block = self.block();

        for arm in arms {
            let matched = self.register();
            self.emit(
                MirInstruction::MatchPattern {
                    destination: matched,
                    source: value,
                    pattern: arm.pattern.clone(),
                },
                arm.span,
            );
            let body_block = self.block();
            let next_block = self.block();
            self.terminate(
                MirTerminator::Branch {
                    condition: matched,
                    then_block: body_block,
                    else_block: next_block,
                },
                arm.span,
            );

            self.current = body_block;
            self.expression_into(&arm.expression, target)?;
            self.terminate(MirTerminator::Goto(join_block), arm.span);
            self.current = next_block;
        }

        self.terminate(MirTerminator::MatchFail, span);
        self.current = join_block;
        // Release the scrutinee at the end of the lexical match. Returned
        // references keep their own guard; unused pattern leases must expire.
        self.clean_scope_value(ScopeCleanup::Register(value), span);
        self.scope_cleanups.pop();
        Ok(())
    }

    pub(super) fn if_expression(
        &mut self,
        condition: &HirExpression,
        then_branch: &[HirStatement],
        else_branch: Option<&HirExpression>,
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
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
        if let ResultTarget::Register(_) = target {
            self.current = normal_exit;
            self.write_constant(target, &HirLiteral::Unit, span);
            let exit = self.block();
            self.terminate(MirTerminator::Goto(exit), span);
            exit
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
        body: &[HirStatement],
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        let iterable = self.expression(iterable)?;
        let iterator = self.register();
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
        let item = self.register();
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
                type_annotation: None,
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
        self.emit(MirInstruction::DropLocal { local: binding }, span);
        self.clean_scope_value(ScopeCleanup::Register(iterator), span);
        Ok(())
    }

    pub(super) fn loop_statement(
        &mut self,
        body: &[HirStatement],
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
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
