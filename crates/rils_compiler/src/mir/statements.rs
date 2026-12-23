use super::*;

impl Builder<'_> {
    pub(super) fn statements(
        &mut self,
        statements: &[HirStatement],
        target: ResultTarget,
        span: Span,
    ) -> Result<(), CompileError> {
        self.scope_cleanups.push(
            statements
                .iter()
                .filter_map(|statement| match statement {
                    HirStatement::DropLocal {
                        local,
                        scope_exit: true,
                        ..
                    } => Some(ScopeCleanup::Local(*local)),
                    _ => None,
                })
                .collect(),
        );
        // HIR appends lexical cleanups after the statement that supplies the block value.
        let tail = statements
            .iter()
            .rposition(|statement| !matches!(statement, HirStatement::DropLocal { .. }));
        let mut previous: Vec<ScopeCleanup> = Vec::new();
        for (index, statement) in statements.iter().enumerate() {
            if !self.is_open() {
                break;
            }
            if matches!(statement, HirStatement::DropLocal { .. }) {
                self.statement(statement, target)?;
                continue;
            }
            // A statement list holds its previous value while evaluating the next
            // statement, including on a break or continue out of this scope.
            if !previous.is_empty() {
                self.scope_cleanups.push(previous.clone());
            }
            let next = if Some(index) == tail {
                self.statement(statement, target)?;
                Vec::new()
            } else {
                self.unused_result(|builder, output| builder.statement(statement, output))?
            };
            if !previous.is_empty() {
                self.scope_cleanups.pop();
                for cleanup in previous.iter().rev().copied() {
                    self.clean_scope_value(cleanup, span);
                }
            }
            previous = next.into_iter().map(ScopeCleanup::Register).collect();
        }
        if tail.is_none() {
            self.write_constant(target, &HirLiteral::Unit, span);
        }
        self.scope_cleanups.pop();
        Ok(())
    }

    fn statement(
        &mut self,
        statement: &HirStatement,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        match statement {
            HirStatement::DefineFunction {
                local,
                function,
                captures,
                span,
            } => {
                let closure_ty = self.function_type(*function);
                let destination = self.register_typed(closure_ty);
                self.emit(
                    MirInstruction::CreateClosure {
                        destination,
                        function: *function,
                        captures: captures.clone(),
                    },
                    *span,
                );
                self.emit(
                    MirInstruction::InitLocal {
                        module_slot: None,
                        local: *local,
                        source: destination,
                    },
                    *span,
                );
                self.write_constant(target, &HirLiteral::Unit, *span);
            }
            HirStatement::Let {
                definition,
                local,
                initializer,
                span,
            } => {
                let source = self.expression(initializer)?;
                let expected = self.local_types[*local].clone();
                let source = self.coerce_register(source, &expected, *span);
                self.emit(
                    MirInstruction::InitLocal {
                        module_slot: definition.and_then(|id| self.module_slots.get(&id).copied()),
                        local: *local,
                        source,
                    },
                    *span,
                );
                self.write_constant(target, &HirLiteral::Unit, *span);
            }
            HirStatement::LetPattern(let_pattern) => self.let_pattern_statement(
                &let_pattern.definitions,
                &let_pattern.pattern,
                &let_pattern.scrutinee_type,
                &let_pattern.initializer,
                let_pattern.else_branch.as_deref(),
                let_pattern.span,
                target,
            )?,
            HirStatement::While {
                condition,
                body,
                span,
            } => self.while_statement(condition, body, *span, target)?,
            HirStatement::Loop {
                body,
                result_type,
                span,
            } => self.loop_statement(body, result_type, *span, target)?,
            HirStatement::For {
                binding,
                iterable,
                iterator_type,
                body,
                span,
            } => self.for_statement(*binding, iterable, iterator_type, body, *span, target)?,
            HirStatement::Return { value, span } => {
                let result = self.register_typed(self.fn_return_type.clone());
                self.optional_expression_into(
                    value.as_ref(),
                    ResultTarget::Register(result),
                    *span,
                )?;
                self.terminate(MirTerminator::Return(result), *span);
            }
            HirStatement::Break { value, span } => {
                let Some(context) = self.loops.last() else {
                    return Err(CompileError::unsupported("`break` outside a loop", *span));
                };
                let result = context.result;
                let break_block = context.break_block;
                let cleanup_depth = context.cleanup_depth;
                self.optional_expression_into(value.as_ref(), result, *span)?;
                self.clean_exiting_scopes(cleanup_depth, *span);
                self.terminate(MirTerminator::Goto(break_block), *span);
            }
            HirStatement::Continue { span } => {
                let Some(context) = self.loops.last() else {
                    return Err(CompileError::unsupported(
                        "`continue` outside a loop",
                        *span,
                    ));
                };
                let continue_block = context.continue_block;
                let cleanup_depth = context.cleanup_depth;
                self.clean_exiting_scopes(cleanup_depth, *span);
                self.terminate(MirTerminator::Goto(continue_block), *span);
            }
            HirStatement::DropLocal { local, span, .. } => {
                self.clean_scope_value(ScopeCleanup::Local(*local), *span);
            }
            HirStatement::Expression {
                expression,
                terminated,
                span,
            } => {
                if *terminated {
                    self.discard_result(*span, |builder, output| {
                        builder.expression_into(expression, output)
                    })?;
                    self.write_constant(target, &HirLiteral::Unit, *span);
                } else {
                    self.expression_into(expression, target)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn optional_expression_into(
        &mut self,
        value: Option<&HirExpression>,
        target: ResultTarget,
        span: Span,
    ) -> Result<(), CompileError> {
        match value {
            Some(value) => self.expression_into(value, target),
            None => {
                self.write_constant(target, &HirLiteral::Unit, span);
                Ok(())
            }
        }
    }
}
