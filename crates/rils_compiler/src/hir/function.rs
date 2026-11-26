use super::*;

impl<'a> FunctionLowerer<'a> {
    #[allow(
        clippy::too_many_arguments,
        reason = "the lowerer borrows one immutable table per compiler identity domain"
    )]
    pub(super) fn new(
        functions: &'a HashMap<String, FunctionId>,
        types: &'a HashMap<String, TypeId>,
        type_definitions: &'a [HirTypeDefinition],
        host_functions: &'a HashMap<String, Vec<HostFunctionDeclaration>>,
        host_methods: &'a HashMap<String, Vec<HostFunctionDeclaration>>,
        host_contract: &'a HostContract,
        expression_ids: &'a rils_frontend::semantic::ExpressionIdentityMap,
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
            in_function: false,
            capture_count: 0,
            generated,
            type_bindings: HashMap::new(),
            type_bounds: HashMap::new(),
            captured: HashSet::new(),
            module_locals: HashMap::new(),
        }
    }

    pub(super) fn lower_entry<'p>(
        mut self,
        initializers: impl IntoIterator<Item = (&'p str, &'p Program)>,
    ) -> Result<HirFunction, CompileError> {
        let mut statements = Vec::new();
        for (namespace, program) in initializers {
            if namespace.is_empty() {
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
        Ok(HirFunction {
            module_locals: self.module_locals,
            capability: rils_frontend::semantic::CallableKind::Shared,
            parameter_capabilities: Vec::new(),
            name: "<script>".into(),
            exported: false,
            parameter_count: 0,
            parameter_types: Vec::new(),
            return_type: None,
            capture_count: 0,
            local_count: self.mutable.len(),
            local_mutability: self.mutable,
            statements,
            span: Span::default(),
        })
    }

    fn initializer_statements(
        &mut self,
        statements: &[Stmt],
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
                    let body = statements.as_ref().ok_or_else(|| {
                        CompileError::unsupported(
                            format!(
                                "external module `{name}` has not been loaded; use compile_file"
                            ),
                            *span,
                        )
                    })?;
                    let namespace = rils_frontend::exports::join_path(&self.namespace, name);
                    self.module_initializer(namespace, body, *span, output)?;
                }
                Stmt::Let {
                    kind: crate::ast::BindingKind::Const(_) | crate::ast::BindingKind::Static(_),
                    ..
                } => {}
                item if is_compile_time_declaration(item) => {}
                item => output.push(self.statement(item)?),
            }
        }
        Ok(())
    }

    fn module_initializer(
        &mut self,
        namespace: String,
        body: &[Stmt],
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
                expression: HirExpression::Block { statements, span },
                terminated: true,
                span,
            });
        }
        Ok(())
    }

    pub(super) fn lower_function(
        mut self,
        declaration: FunctionDeclaration<'_>,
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
        self.return_type = declaration
            .return_type
            .map(|ty| self.signature_type(ty))
            .or_else(|| {
                let definition = self.def_map.definition_at(declaration.name_span)?;
                match definition.inferred_type.as_ref()? {
                    Type::Function { return_type, .. } if return_type.is_type_witness() => {
                        Some(self.resolved_signature_type(return_type))
                    }
                    _ => None,
                }
            });
        let parameter_types = declaration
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
            })
            .collect();
        for parameter in declaration.parameters {
            let local = self.mutable.len();
            self.mutable.push(parameter.mutable);
            self.scopes[0].insert(parameter.name.clone(), local);
        }
        let statements = self.statements(&declaration.body.statements)?;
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
            return_type: self.return_type,
            capture_count: self.capture_count,
            local_count: self.mutable.len(),
            local_mutability: self.mutable,
            statements,
            span: declaration.span,
        })
    }

    pub(super) fn statements(
        &mut self,
        statements: &[Stmt],
    ) -> Result<Vec<HirStatement>, CompileError> {
        statements
            .iter()
            .map(|statement| self.statement(statement))
            .collect()
    }

    pub(super) fn statement(&mut self, statement: &Stmt) -> Result<HirStatement, CompileError> {
        match statement {
            Stmt::Let {
                name,
                name_span,
                mutable,
                type_annotation,
                initializer,
                span,
                ..
            } => {
                let type_annotation = type_annotation
                    .as_ref()
                    .map(|ty| self.signature_type(ty))
                    .or_else(|| {
                        self.expression_type(initializer)
                            .map(|ty| self.resolved_signature_type(&ty))
                    });
                let initializer = self.expression(initializer)?;
                let local = self.mutable.len();
                self.mutable.push(*mutable);
                self.scopes.last_mut().unwrap().insert(name.clone(), local);
                Ok(HirStatement::Let {
                    definition: self.def_map.resolution(*name_span),
                    local,
                    initializer,
                    type_annotation,
                    span: *span,
                })
            }
            Stmt::While {
                condition,
                body,
                span,
            } => Ok(HirStatement::While {
                condition: self.expression(condition)?,
                body: self.block_statements(body)?,
                span: *span,
            }),
            Stmt::Loop { body, span } => Ok(HirStatement::Loop {
                body: self.block_statements(body)?,
                span: *span,
            }),
            Stmt::For {
                binding,
                iterable,
                body,
                span,
                ..
            } => {
                if let Some(target) = self.expression_type(iterable) {
                    self.remember_concrete_type(&target);
                }
                let iterable = self.expression(iterable)?;
                let local = self.mutable.len();
                self.mutable.push(false);
                self.scopes.push(HashMap::new());
                self.scopes
                    .last_mut()
                    .unwrap()
                    .insert(binding.clone(), local);
                let body = self.block_statements(body);
                self.scopes.pop();
                Ok(HirStatement::For {
                    binding: local,
                    iterable,
                    body: body?,
                    span: *span,
                })
            }
            Stmt::Return { value, span } if self.in_function => {
                let value = value
                    .as_ref()
                    .map(|value| self.expression(value))
                    .transpose()?;
                Ok(HirStatement::Return { value, span: *span })
            }
            Stmt::Break { value, span } => Ok(HirStatement::Break {
                value: value
                    .as_ref()
                    .map(|value| self.expression(value))
                    .transpose()?,
                span: *span,
            }),
            Stmt::Continue { span } => Ok(HirStatement::Continue { span: *span }),
            Stmt::Expr {
                expression,
                terminated,
            } => {
                let expression_value = self.expression(expression)?;
                Ok(HirStatement::Expression {
                    expression: expression_value,
                    terminated: *terminated,
                    span: expression.span(),
                })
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
            } => {
                if generic_parameters
                    .iter()
                    .flat_map(|parameter| &parameter.bounds)
                    .any(|bound| {
                        rils_frontend::semantic::callable_contract_signature(
                            &self.signature_type(bound),
                        )
                        .is_some()
                    })
                {
                    return Err(CompileError::unsupported(
                        "callable bounds on local generic functions require concrete instantiation, which is not supported yet",
                        *name_span,
                    ));
                }
                let local = self.mutable.len();
                self.mutable.push(false);
                self.scopes.last_mut().unwrap().insert(name.clone(), local);

                let mut visible = HashMap::new();
                for scope in &self.scopes {
                    visible.extend(scope.iter().map(|(name, local)| (name.clone(), *local)));
                }
                let mut captured = visible.into_iter().collect::<Vec<_>>();
                captured.sort_by_key(|(_, local)| *local);
                let captures = captured.iter().map(|(_, local)| *local).collect::<Vec<_>>();
                self.captured.extend(captures.iter().copied());

                let function = self.generated.next_id.get();
                self.generated.next_id.set(function + 1);
                let mut child = FunctionLowerer::new(
                    self.functions,
                    self.types,
                    self.type_definitions,
                    self.host_functions,
                    self.host_methods,
                    self.host_contract,
                    self.expression_ids,
                    self.typeck_results,
                    self.def_map,
                    self.declaration_types,
                    self.resolved_definitions,
                    self.trait_callables,
                    self.generated.clone(),
                );
                child.in_function = true;
                child.capture_count = captures.len();
                child.mutable = captures.iter().map(|local| self.mutable[*local]).collect();
                child.scopes[0] = captured
                    .into_iter()
                    .enumerate()
                    .map(|(capture, (name, _))| (name, capture))
                    .collect();
                let qualified_name = format!("{}${}@{}", self.namespace, name, span.start);
                child.type_bindings = self.type_bindings.clone();
                child.type_bounds = self.type_bounds.clone();
                let lowered = child.lower_function(FunctionDeclaration {
                    owner_parameter_count: 0,
                    generic_parameters: Vec::new(),
                    name,
                    name_span: *name_span,
                    qualified_name,
                    parameters,
                    return_type: return_type.as_ref(),
                    body,
                    span: *span,
                    exported: false,
                    self_type: self.self_type.clone(),
                    trait_type: None,
                    source_method: None,
                })?;
                self.generated
                    .functions
                    .borrow_mut()
                    .push((function, lowered));
                Ok(HirStatement::DefineFunction {
                    local,
                    function,
                    captures,
                    span: *span,
                })
            }
            unsupported => Err(CompileError::unsupported(
                "this declaration is not supported by the bytecode backend yet",
                statement_span(unsupported),
            )),
        }
    }
}
