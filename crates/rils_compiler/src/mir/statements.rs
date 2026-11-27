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
                    HirStatement::DropLocal { local, .. } => Some(ScopeCleanup::Local(*local)),
                    _ => None,
                })
                .collect(),
        );
        // HIR appends lexical cleanups after the statement that supplies the block value.
        let tail = statements
            .iter()
            .rposition(|statement| !matches!(statement, HirStatement::DropLocal { .. }));
        let mut previous = None;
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
            if let Some(cleanup) = previous {
                self.scope_cleanups.push(vec![cleanup]);
            }
            let next = if Some(index) == tail {
                self.statement(statement, target)?;
                None
            } else {
                self.unused_result(|builder, output| builder.statement(statement, output))?
            };
            if let Some(cleanup) = previous {
                self.scope_cleanups.pop();
                self.clean_scope_value(cleanup, span);
            }
            previous = next.map(ScopeCleanup::Register);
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
                let destination = self.register();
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
                        type_annotation: None,
                    },
                    *span,
                );
                self.write_constant(target, &HirLiteral::Unit, *span);
            }
            HirStatement::Let {
                definition,
                local,
                initializer,
                type_annotation,
                span,
            } => {
                let source = self.expression(initializer)?;
                self.emit(
                    MirInstruction::InitLocal {
                        module_slot: definition.and_then(|id| self.module_slots.get(&id).copied()),
                        local: *local,
                        source,
                        type_annotation: type_annotation.clone(),
                    },
                    *span,
                );
                self.write_constant(target, &HirLiteral::Unit, *span);
            }
            HirStatement::While {
                condition,
                body,
                span,
            } => self.while_statement(condition, body, *span, target)?,
            HirStatement::Loop { body, span } => self.loop_statement(body, *span, target)?,
            HirStatement::For {
                binding,
                iterable,
                body,
                span,
            } => self.for_statement(*binding, iterable, body, *span, target)?,
            HirStatement::Return { value, span } => {
                let result = self.register();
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
            HirStatement::DropLocal { local, span } => {
                self.emit(MirInstruction::DropLocal { local: *local }, *span);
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
