use super::*;

impl<'a> FunctionLowerer<'a> {
    #[allow(
        clippy::too_many_arguments,
        reason = "the lowerer borrows one immutable table per compiler identity domain"
    )]
    pub(super) fn new(
        functions: &'a HashMap<String, FunctionId>,
        types: &'a TypeSymbols,
        type_definitions: &'a [HirTypeDefinition],
        host_functions: &'a HashMap<String, Vec<HostFunctionDeclaration>>,
        host_methods: &'a HashMap<String, Vec<HostFunctionDeclaration>>,
        host_contract: &'a HostContract,
        expression_ids: &'a rils_frontend::semantic::ExpressionIdentityMap,
        pattern_ids: &'a rils_frontend::semantic::PatternIdentityMap,
        typeck_results: &'a rils_frontend::semantic::TypeckResults,
        def_map: &'a rils_frontend::semantic::DefMap,
        declaration_types: &'a rils_frontend::semantic::DeclarationTypeResolver,
        resolved_definitions: &'a HashMap<rils_frontend::DefId, MethodInfo>,
        trait_callables: &'a TraitCallables,
        generated: GeneratedFunctions<'a>,
    ) -> Self {
        Self {
            functions,
            types,
            type_definitions,
            host_functions,
            host_methods,
            host_contract,
            expression_ids,
            pattern_ids,
            typeck_results,
            def_map,
            declaration_types,
            resolved_definitions,
            trait_callables,
            namespace: String::new(),
            self_type: None,
            return_type: None,
            scopes: vec![HashMap::new()],
            mutable: Vec::new(),
            local_types: Vec::new(),
            in_function: false,
            has_module_graph: false,
            capture_count: 0,
            generated,
            type_bindings: HashMap::new(),
            type_bounds: HashMap::new(),
            captured: HashSet::new(),
            module_locals: HashMap::new(),
            local_by_def_span: HashMap::new(),
        }
    }

    pub(super) fn lower_entry(
        mut self,
        initializers: impl IntoIterator<Item = (&'a str, &'a Program)>,
        has_module_graph: bool,
    ) -> Result<HirFunction, CompileError> {
        self.has_module_graph = has_module_graph;
        let mut statements = Vec::new();
        let mut entry_return_type = Type::Unit;
        for (namespace, program) in initializers {
            if namespace.is_empty() {
                entry_return_type = self.statements_result_type(&program.statements);
                self.initializer_statements(&program.statements, &mut statements)?;
            } else if let Some(first) = program.statements.first() {
                self.module_initializer(
                    namespace.to_owned(),
                    &program.statements,
                    first.span(),
                    &mut statements,
                )?;
            }
        }
        let mut captured_locals = self.captured.into_iter().collect::<Vec<_>>();
        captured_locals.sort_unstable();
        Ok(HirFunction {
            module_locals: self.module_locals,
            capability: rils_frontend::semantic::CallableKind::Shared,
            parameter_capabilities: Vec::new(),
            name: "<script>".into(),
            exported: false,
            parameter_count: 0,
            parameter_types: Vec::new(),
            return_type: entry_return_type,
            capture_count: 0,
            captured_locals,
            local_count: self.mutable.len(),
            local_mutability: self.mutable,
            local_types: self.local_types,
            statements,
            span: Span::default(),
        })
    }

    pub(super) fn statements_result_type(&self, statements: &[Stmt]) -> Type {
        let last = statements.iter().rev().find(|statement| {
            !matches!(
                statement,
                Stmt::Let {
                    kind: crate::ast::BindingKind::Const(_) | crate::ast::BindingKind::Static(_),
                    ..
                }
            ) && !is_compile_time_declaration(statement)
        });
        match last {
            Some(Stmt::Expr {
                expression,
                terminated: false,
            }) => self
                .expression_type(expression)
                .filter(Type::is_concrete_type)
                .unwrap_or(Type::Unit),
            Some(
                Stmt::Loop { body, .. }
                | Stmt::While { body, .. }
                | Stmt::WhileLet { body, .. }
                | Stmt::For { body, .. },
            ) => self.loop_result_type(body),
            _ => Type::Unit,
        }
    }

    pub(super) fn loop_result_type(&self, body: &Block) -> Type {
        let mut found: Option<Type> = None;
        self.collect_loop_break_types(body, &mut found);
        found.unwrap_or(Type::Unit)
    }

    fn collect_loop_break_types(&self, block: &Block, found: &mut Option<Type>) {
        for statement in &block.statements {
            match statement {
                Stmt::Break { value, .. } => {
                    if let Some(expr) = value {
                        self.collect_expr_loop_break_types(expr, found);
                    }
                    let ty = value
                        .as_ref()
                        .and_then(|expr| self.expression_type(expr))
                        .filter(Type::is_concrete_type)
                        .unwrap_or(Type::Unit);
                    *found = Some(match found.take() {
                        Some(existing) => {
                            crate::types::merge_types(&existing, &ty).unwrap_or(existing)
                        }
                        None => ty,
                    });
                }
                Stmt::Expr { expression, .. }
                | Stmt::Return {
                    value: Some(expression),
                    ..
                } => self.collect_expr_loop_break_types(expression, found),
                Stmt::Let {
                    initializer,
                    else_branch,
                    ..
                } => {
                    self.collect_expr_loop_break_types(initializer, found);
                    if let Some(else_branch) = else_branch {
                        self.collect_loop_break_types(else_branch, found);
                    }
                }
                // Nested loop bodies capture their own `break`, but their condition/iterable
                // expressions still evaluate in the enclosing loop.
                Stmt::While { condition, .. } => {
                    self.collect_expr_loop_break_types(condition, found);
                }
                Stmt::WhileLet { value, .. } => {
                    self.collect_expr_loop_break_types(value, found);
                }
                Stmt::For { iterable, .. } => {
                    self.collect_expr_loop_break_types(iterable, found);
                }
                _ => {}
            }
        }
    }

    fn collect_expr_loop_break_types(&self, expression: &Expr, found: &mut Option<Type>) {
        match expression {
            Expr::Literal { .. }
            | Expr::Variable { .. }
            | Expr::Path { .. }
            | Expr::GenericPath { .. }
            | Expr::QualifiedPath { .. }
            | Expr::Closure { .. } => {}
            Expr::Block(block) => self.collect_loop_break_types(block, found),
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.collect_expr_loop_break_types(condition, found);
                self.collect_loop_break_types(then_branch, found);
                if let Some(branch) = else_branch {
                    self.collect_expr_loop_break_types(branch, found);
                }
            }
            Expr::IfLet {
                value,
                then_branch,
                else_branch,
                ..
            } => {
                self.collect_expr_loop_break_types(value, found);
                self.collect_loop_break_types(then_branch, found);
                if let Some(branch) = else_branch {
                    self.collect_expr_loop_break_types(branch, found);
                }
            }
            Expr::Match { value, arms, .. } => {
                self.collect_expr_loop_break_types(value, found);
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        self.collect_expr_loop_break_types(guard, found);
                    }
                    self.collect_expr_loop_break_types(&arm.expression, found);
                }
            }
            Expr::Member { object, .. }
            | Expr::Try {
                operand: object, ..
            }
            | Expr::Borrow { target: object, .. }
            | Expr::Unary {
                operand: object, ..
            }
            | Expr::Cast {
                operand: object, ..
            } => self.collect_expr_loop_break_types(object, found),
            Expr::Index {
                object: left,
                index: right,
                ..
            }
            | Expr::Assign {
                target: left,
                value: right,
                ..
            }
            | Expr::Binary { left, right, .. }
            | Expr::Logical { left, right, .. }
            | Expr::Range {
                start: left,
                end: right,
                ..
            } => {
                self.collect_expr_loop_break_types(left, found);
                self.collect_expr_loop_break_types(right, found);
            }
            Expr::Tuple { elements, .. } => {
                for element in elements {
                    self.collect_expr_loop_break_types(element, found);
                }
            }
            Expr::Array {
                elements, repeat, ..
            } => {
                for element in elements {
                    self.collect_expr_loop_break_types(element, found);
                }
                if let Some(count) = repeat {
                    self.collect_expr_loop_break_types(count, found);
                }
            }
            Expr::RecordLiteral { fields, .. } => {
                for field in fields {
                    self.collect_expr_loop_break_types(&field.value, found);
                }
            }
            Expr::Call {
                callee, arguments, ..
            } => {
                self.collect_expr_loop_break_types(callee, found);
                for argument in arguments {
                    self.collect_expr_loop_break_types(argument, found);
                }
            }
        }
    }

    fn initializer_statements(
        &mut self,
        statements: &'a [Stmt],
        output: &mut Vec<HirStatement>,
    ) -> Result<(), CompileError> {
        for statement in statements {
            match statement {
                Stmt::Module {
                    name,
                    statements,
                    span,
                    ..
                } => {
                    let Some(body) = statements.as_ref() else {
                        if self.has_module_graph {
                            continue;
                        }
                        return Err(CompileError::unsupported(
                            format!(
                                "external module `{name}` has not been loaded; use compile_file"
                            ),
                            *span,
                        ));
                    };
                    let namespace = rils_frontend::exports::join_path(&self.namespace, name);
                    self.module_initializer(namespace, body, *span, output)?;
                }
                Stmt::Let {
                    kind: crate::ast::BindingKind::Const(_) | crate::ast::BindingKind::Static(_),
                    ..
                } => {}
                item if is_compile_time_declaration(item) => {}
                item => {
                    let stmt_span = item.span();
                    if let Some(statement) = self.statement(item)? {
                        output.push(statement);
                    }
                    self.push_early_drops(stmt_span, output);
                }
            }
        }
        Ok(())
    }

    fn module_initializer(
        &mut self,
        namespace: String,
        body: &'a [Stmt],
        span: Span,
        output: &mut Vec<HirStatement>,
    ) -> Result<(), CompileError> {
        let parent = std::mem::replace(&mut self.namespace, namespace);
        self.scopes.push(HashMap::new());
        let mut statements = Vec::new();
        self.initializer_statements(body, &mut statements)?;
        self.scopes.pop();
        self.namespace = parent;
        // A module declaration evaluates to unit even when its body ends in a value.
        if !statements.is_empty() || !output.is_empty() {
            output.push(HirStatement::Expression {
                expression: HirExpression::Block {
                    statements,
                    result_type: Type::Unit,
                    span,
                },
                terminated: true,
                span,
            });
        }
        Ok(())
    }

    pub(super) fn lower_function(
        mut self,
        declaration: FunctionDeclaration<'a>,
    ) -> Result<HirFunction, CompileError> {
        self.in_function = true;
        self.namespace = declaration
            .qualified_name
            .rsplit_once("::")
            .map_or_else(String::new, |(namespace, _)| namespace.to_string());
        self.self_type = declaration.self_type;
        if let Some(required) = declaration.trait_type {
            self.type_bounds.insert("Self".into(), vec![required]);
        }
        let preset_return_type = self.return_type.take();
        self.return_type = declaration
            .return_type
            .map(|ty| self.signature_type(ty))
            .or(preset_return_type)
            .or_else(|| {
                let definition = self
                    .def_map
                    .definition_at(declaration.name_span)
                    .filter(|def| def.name == declaration.name)?;
                match definition.inferred_type.as_ref()? {
                    Type::Function { return_type, .. } if return_type.is_type_witness() => {
                        Some(self.resolved_signature_type(return_type))
                    }
                    _ => None,
                }
            });
        let parameter_types: Vec<Type> = declaration
            .parameters
            .iter()
            .map(|parameter| {
                parameter
                    .type_annotation
                    .as_ref()
                    .map(|ty| self.signature_type(ty))
                    .or_else(|| {
                        (parameter.name == "self" && self.self_type.is_some())
                            .then(|| self.signature_type(&Type::named("Self")))
                    })
                    .or_else(|| {
                        let definition = self
                            .def_map
                            .definition_at(parameter.span)
                            .filter(|def| def.name == parameter.name)?;
                        definition
                            .inferred_type
                            .as_ref()
                            .filter(|ty| ty.is_type_witness())
                            .map(|ty| self.resolved_signature_type(ty))
                    })
                    .unwrap_or(Type::Unit)
            })
            .collect();
        for (parameter, ty) in declaration.parameters.iter().zip(&parameter_types) {
            let local = self.mutable.len();
            self.mutable.push(parameter.mutable);
            self.local_types.push(ty.clone());
            self.local_by_def_span.insert(parameter.span, local);
            self.scopes[0].insert(parameter.name.clone(), ScopedBinding::Local(local));
        }
        let statements = self.statements(&declaration.body.statements)?;
        let resolved_return_type = self
            .return_type
            .clone()
            .filter(Type::is_concrete_type)
            .unwrap_or_else(|| self.statements_result_type(&declaration.body.statements));
        let parameter_capabilities = self
            .typeck_results
            .callable_capabilities
            .parameters(declaration.body.span)
            .map_or_else(|| vec![None; declaration.parameters.len()], <[_]>::to_vec);
        let exported = declaration.exported
            && declaration
                .qualified_name
                .rsplit_once("::")
                .is_none_or(|(owner, _)| {
                    rils_frontend::exports::is_public_module_path(
                        self.declaration_types.module_exports(),
                        owner,
                    )
                });
        let mut captured_locals = self.captured.into_iter().collect::<Vec<_>>();
        captured_locals.sort_unstable();
        Ok(HirFunction {
            module_locals: self.module_locals,
            capability: self
                .typeck_results
                .callable_capabilities
                .body(declaration.body.span)
                .unwrap_or(rils_frontend::semantic::CallableKind::Once),
            parameter_capabilities,
            name: declaration.qualified_name,
            exported,
            parameter_count: declaration.parameters.len(),
            parameter_types,
            return_type: resolved_return_type,
            capture_count: self.capture_count,
            captured_locals,
            local_count: self.mutable.len(),
            local_mutability: self.mutable,
            local_types: self.local_types,
            statements,
            span: declaration.span,
        })
    }

    pub(super) fn statements(
        &mut self,
        statements: &'a [Stmt],
    ) -> Result<Vec<HirStatement>, CompileError> {
        let mut lowered = Vec::with_capacity(statements.len());
        for statement in statements {
            let stmt_span = statement.span();
            if let Some(statement) = self.statement(statement)? {
                lowered.push(statement);
            }
            self.push_early_drops(stmt_span, &mut lowered);
        }
        Ok(lowered)
    }

    fn push_early_drops(&self, stmt_span: Span, output: &mut Vec<HirStatement>) {
        for &def_span in self.typeck_results.early_drops_after(stmt_span) {
            if let Some(&local) = self.local_by_def_span.get(&def_span)
                && self.should_drop_local_on_scope_exit(local)
            {
                output.push(HirStatement::DropLocal {
                    local,
                    scope_exit: false,
                    span: stmt_span,
                });
            }
        }
    }

    pub(super) fn statement(
        &mut self,
        statement: &'a Stmt,
    ) -> Result<Option<HirStatement>, CompileError> {
        match statement {
            Stmt::Let {
                pattern,
                type_annotation,
                initializer,
                else_branch,
                span,
                ..
            } => self.lower_let_statement(
                pattern,
                type_annotation.as_ref(),
                initializer,
                else_branch.as_ref(),
                *span,
            ),
            Stmt::While {
                condition,
                body,
                span,
            } => Ok(Some(HirStatement::While {
                condition: self.expression(condition)?,
                body: self.block_statements(body)?,
                span: *span,
            })),
            Stmt::WhileLet {
                pattern,
                value,
                body,
                span,
            } => self.lower_while_let_statement(pattern, value, body, *span),
            Stmt::Loop { body, span } => Ok(Some(HirStatement::Loop {
                result_type: self.loop_result_type(body),
                body: self.block_statements(body)?,
                span: *span,
            })),
            Stmt::For {
                pattern,
                iterable,
                body,
                span,
                ..
            } => self.lower_for_statement(pattern, iterable, body, *span),
            Stmt::Return { value, span } if self.in_function => {
                let value = value
                    .as_ref()
                    .map(|value| self.expression(value))
                    .transpose()?;
                Ok(Some(HirStatement::Return { value, span: *span }))
            }
            Stmt::Break { value, span } => Ok(Some(HirStatement::Break {
                value: value
                    .as_ref()
                    .map(|value| self.expression(value))
                    .transpose()?,
                span: *span,
            })),
            Stmt::Continue { span } => Ok(Some(HirStatement::Continue { span: *span })),
            Stmt::Expr {
                expression,
                terminated,
            } => {
                let expression_value = self.expression(expression)?;
                Ok(Some(HirStatement::Expression {
                    expression: expression_value,
                    terminated: *terminated,
                    span: expression.span(),
                }))
            }
            Stmt::Function {
                name,
                name_span,
                generic_parameters,
                parameters,
                return_type,
                body,
                span,
                ..
            } => self.lower_local_function(
                name,
                *name_span,
                generic_parameters,
                parameters,
                return_type.as_ref(),
                body,
                *span,
            ),
            unsupported => Err(CompileError::unsupported(
                "this declaration is not supported by the bytecode backend yet",
                statement_span(unsupported),
            )),
        }
    }

    #[inline(never)]
    fn lower_let_statement(
        &mut self,
        pattern: &'a crate::ast::Pattern,
        type_annotation: Option<&'a Type>,
        initializer: &'a Expr,
        else_branch: Option<&'a Block>,
        span: Span,
    ) -> Result<Option<HirStatement>, CompileError> {
        let plan = self
            .typeck_results
            .executable_pattern(self.pattern_id(pattern)?)
            .ok_or_else(|| {
                CompileError::new("`let` statement has no resolved pattern", pattern.span())
            })?;
        if else_branch.is_none()
            && let rils_frontend::semantic::ResolvedPattern::Binding(resolved) = plan
            && let Some((name, name_span, mutable)) = pattern.simple_binding()
        {
            let local_type = type_annotation
                .map(|ty| self.signature_type(ty))
                .or_else(|| {
                    self.expression_type(initializer)
                        .map(|ty| self.resolved_signature_type(&ty))
                })
                .or_else(|| {
                    self.def_map
                        .definition_at(name_span)
                        .and_then(|def| def.inferred_type.as_ref())
                        .map(|ty| self.resolved_signature_type(ty))
                })
                .filter(Type::is_concrete_type)
                .unwrap_or(Type::Unit);
            let definition = self.def_map.resolution(name_span);
            if let Some(id) = definition {
                self.generated
                    .module_bindings
                    .borrow_mut()
                    .update_let_type(id, local_type.clone());
            }
            let initializer = self.expression(initializer)?;
            let local = self.mutable.len();
            self.mutable.push(mutable || resolved.mutable);
            self.local_types.push(local_type);
            self.local_by_def_span.insert(name_span, local);
            self.scopes
                .last_mut()
                .unwrap()
                .insert(name.to_owned(), ScopedBinding::Local(local));
            return Ok(Some(HirStatement::Let {
                definition,
                local,
                initializer,
                span,
            }));
        }
        let scrutinee_type = type_annotation
            .map(|ty| self.signature_type(ty))
            .or_else(|| {
                self.expression_type(initializer)
                    .map(|ty| self.resolved_signature_type(&ty))
            })
            .filter(Type::is_concrete_type)
            .unwrap_or(Type::Unit);
        let initializer = self.expression(initializer)?;
        let else_branch = else_branch
            .map(|block| self.block_statements(block))
            .transpose()?;
        let mut bound_locals = HashMap::new();
        let lowered_pattern = self.pattern(
            plan,
            &scrutinee_type,
            None,
            false,
            &mut bound_locals,
            pattern.span(),
        )?;
        self.record_pattern_def_spans(pattern);
        let mut seen = HashSet::new();
        let mut definitions = Vec::new();
        self.collect_pattern_definitions(pattern, &mut seen, &mut definitions);
        for &(local, id) in &definitions {
            self.generated
                .module_bindings
                .borrow_mut()
                .update_let_type(id, self.local_types[local].clone());
        }
        Ok(Some(HirStatement::LetPattern(Box::new(HirLetPattern {
            definitions,
            pattern: lowered_pattern,
            scrutinee_type,
            initializer,
            else_branch,
            span,
        }))))
    }

    #[inline(never)]
    fn lower_while_let_statement(
        &mut self,
        pattern: &'a crate::ast::Pattern,
        value: &'a Expr,
        body: &'a Block,
        span: Span,
    ) -> Result<Option<HirStatement>, CompileError> {
        let scrutinee_type = self
            .expression_type(value)
            .filter(Type::is_concrete_type)
            .unwrap_or(Type::Unit);
        let value = Box::new(self.expression(value)?);
        let plan = self
            .typeck_results
            .executable_pattern(self.pattern_id(pattern)?)
            .ok_or_else(|| {
                CompileError::new("`while let` has no resolved pattern", pattern.span())
            })?;
        let first_local = self.mutable.len();
        self.scopes.push(HashMap::new());
        let mut arm_locals = HashMap::new();
        let lowered_pattern = self.pattern(
            plan,
            &scrutinee_type,
            None,
            false,
            &mut arm_locals,
            pattern.span(),
        )?;
        self.record_pattern_def_spans(pattern);
        let after_pattern_local = self.mutable.len();
        let mut body_statements = self.block_statements(body)?;
        self.scopes.pop();
        if let Some(HirStatement::Expression { terminated, .. }) = body_statements
            .iter_mut()
            .rev()
            .find(|stmt| !matches!(stmt, HirStatement::DropLocal { .. }))
        {
            *terminated = true;
        }
        for local in (first_local..after_pattern_local).rev() {
            if self.should_drop_local_on_scope_exit(local) {
                body_statements.push(HirStatement::DropLocal {
                    local,
                    scope_exit: true,
                    span: body.span,
                });
            }
        }
        let then_arm = HirMatchArm {
            pattern: lowered_pattern,
            guard: None,
            expression: HirExpression::Block {
                statements: body_statements,
                result_type: Type::Unit,
                span: body.span,
            },
            span: pattern.span(),
        };
        let break_arm = HirMatchArm {
            pattern: HirPattern::Wildcard,
            guard: None,
            expression: HirExpression::Block {
                statements: vec![HirStatement::Break { value: None, span }],
                result_type: Type::Unit,
                span,
            },
            span,
        };
        Ok(Some(HirStatement::Loop {
            result_type: Type::Unit,
            body: vec![HirStatement::Expression {
                expression: HirExpression::Match {
                    value,
                    scrutinee_type,
                    arms: vec![then_arm, break_arm],
                    result_type: Type::Unit,
                    span,
                },
                terminated: true,
                span,
            }],
            span,
        }))
    }

    #[inline(never)]
    fn lower_for_statement(
        &mut self,
        pattern: &'a crate::ast::Pattern,
        iterable: &'a Expr,
        body: &'a Block,
        span: Span,
    ) -> Result<Option<HirStatement>, CompileError> {
        let iterable_type = self.expression_type(iterable);
        if let Some(target) = &iterable_type {
            self.remember_concrete_type(target);
        }
        let iterator_type = iterable_type
            .as_ref()
            .map(|ty| self.resolve_iterator_type(ty))
            .unwrap_or(Type::Unit);
        let plan = self
            .typeck_results
            .executable_pattern(self.pattern_id(pattern)?)
            .ok_or_else(|| {
                CompileError::new("`for` loop has no resolved pattern", pattern.span())
            })?;
        if let rils_frontend::semantic::ResolvedPattern::Binding(resolved) = plan
            && let Some((binding, binding_span, mutable)) = pattern.simple_binding()
        {
            let item_type = self
                .def_map
                .definition_at(binding_span)
                .and_then(|def| def.inferred_type.as_ref())
                .map(|ty| self.resolved_signature_type(ty))
                .filter(Type::is_concrete_type)
                .or_else(|| {
                    iterable_type
                        .as_ref()
                        .and_then(|ty| self.resolve_iterable_item_type(ty))
                })
                .unwrap_or(Type::Unit);
            let iterable = self.expression(iterable)?;
            let local = self.mutable.len();
            self.mutable.push(mutable || resolved.mutable);
            self.local_types.push(item_type);
            self.local_by_def_span.insert(binding_span, local);
            self.scopes.push(HashMap::new());
            self.scopes
                .last_mut()
                .unwrap()
                .insert(binding.to_owned(), ScopedBinding::Local(local));
            let body = self.block_statements(body);
            self.scopes.pop();
            return Ok(Some(HirStatement::For {
                binding: local,
                iterable,
                iterator_type,
                body: body?,
                span,
            }));
        }
        let item_type = iterable_type
            .as_ref()
            .and_then(|ty| self.resolve_iterable_item_type(ty))
            .filter(Type::is_concrete_type)
            .unwrap_or(Type::Unit);
        let iterable = self.expression(iterable)?;
        let item_local = self.mutable.len();
        self.mutable.push(false);
        self.local_types.push(item_type.clone());
        let first_pattern_local = self.mutable.len();
        self.scopes.push(HashMap::new());
        let mut pattern_locals = HashMap::new();
        let lowered_pattern = self.pattern(
            plan,
            &item_type,
            None,
            false,
            &mut pattern_locals,
            pattern.span(),
        )?;
        self.record_pattern_def_spans(pattern);
        let after_pattern_local = self.mutable.len();
        let inner_body = self.block_statements(body);
        self.scopes.pop();
        let inner_body = inner_body?;
        let mut wrapped_body =
            Vec::with_capacity(1 + inner_body.len() + (after_pattern_local - first_pattern_local));
        wrapped_body.push(HirStatement::LetPattern(Box::new(HirLetPattern {
            definitions: Vec::new(),
            pattern: lowered_pattern,
            scrutinee_type: item_type,
            initializer: HirExpression::Local {
                local: item_local,
                span: pattern.span(),
            },
            else_branch: None,
            span: pattern.span(),
        })));
        wrapped_body.extend(inner_body);
        for local in (first_pattern_local..after_pattern_local).rev() {
            if self.should_drop_local_on_scope_exit(local) {
                wrapped_body.push(HirStatement::DropLocal {
                    local,
                    scope_exit: true,
                    span: body.span,
                });
            }
        }
        Ok(Some(HirStatement::For {
            binding: item_local,
            iterable,
            iterator_type,
            body: wrapped_body,
            span,
        }))
    }
}
