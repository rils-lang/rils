//! Prepare nominal declarations in their defining scope before module initializers run.
use super::*;

#[derive(Default)]
pub(in crate::interpreter) struct PreparedModule {
    children: HashMap<String, (Rc<ModuleValue>, PreparedModule)>,
    linked: imports::LinkedImports,
}

fn nominal_item(statement: &Stmt) -> Option<&str> {
    match statement {
        Stmt::Struct { name, .. } | Stmt::Enum { name, .. } | Stmt::Trait { name, .. } => {
            Some(name)
        }
        _ => None,
    }
}

impl Interpreter {
    /// Check before installing a new semantic resolver. A rejected declaration
    /// must never change the slots used to interpret values already in the Engine.
    pub(in crate::interpreter) fn check_root_type_names(
        &self,
        statements: &[Stmt],
    ) -> Result<(), RuntimeError> {
        let environment = self.globals.borrow();
        let mut seen = HashSet::new();
        for statement in statements {
            let name = match statement {
                Stmt::TypeAlias { name, .. }
                | Stmt::Module {
                    name,
                    statements: Some(_),
                    ..
                } => Some(name.as_str()),
                _ => nominal_item(statement),
            };
            let Some(name) = name else { continue };
            if environment.contains_local(name) || !seen.insert(name) {
                return Err(RuntimeError::new(
                    format!("name `{name}` is already defined"),
                    statement.span(),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn prepare_aliases(
        &self,
        statements: &[Stmt],
        environment: &EnvironmentRef,
    ) -> Result<(), RuntimeError> {
        for statement in statements {
            if let Stmt::TypeAlias {
                name,
                generic_parameters,
                target,
                span,
                ..
            } = statement
            {
                if environment.borrow().contains_local(name) {
                    return Err(RuntimeError::new(
                        format!("name `{name}` is already defined"),
                        *span,
                    ));
                }
                let declaration_name = environment.borrow().qualified_type_name(name);
                environment.borrow_mut().define(
                    name.clone(),
                    crate::value::Declaration::TypeAlias(Rc::new(TypeAliasType {
                        name: declaration_name,
                        generic_parameters: generic_parameters.clone(),
                        target: target.clone(),
                    })),
                    false,
                    None,
                );
            }
        }
        Ok(())
    }

    pub(in crate::interpreter) fn prepare_module(
        &mut self,
        statements: &[Stmt],
        environment: &EnvironmentRef,
    ) -> Result<PreparedModule, RuntimeError> {
        self.prepare_aliases(statements, environment)?;
        let mut prepared = PreparedModule::default();
        let mut positions = HashMap::new();
        for (index, statement) in statements.iter().enumerate() {
            if let Stmt::Let {
                kind: crate::ast::BindingKind::Const(_) | crate::ast::BindingKind::Static(_),
                pattern,
                ..
            } = statement
            {
                let Some((name, name_span, _)) = pattern.simple_binding() else {
                    continue;
                };
                let scope = environment.borrow();
                if scope.contains_local(name) {
                    return Err(RuntimeError::new(
                        format!("name `{name}` is already defined"),
                        name_span,
                    ));
                }
                let context = crate::runtime_builtins::NativeOwnedContext::from_environment(&scope);
                let slot = scope
                    .module_data_slot(name, &context)
                    .map_err(|msg| RuntimeError::new(msg, name_span))?;
                drop(scope);
                environment.borrow_mut().define_slot(name.to_owned(), slot);
            } else if let Stmt::Let { pattern, .. } = statement {
                pattern.for_each_binding(&mut |name, _, _| {
                    positions.entry(name.to_owned()).or_insert(index);
                });
            }
        }
        let positions = Rc::new(positions);
        for (index, statement) in statements.iter().enumerate() {
            if matches!(statement, Stmt::Function { .. }) {
                let scope = Environment::child(environment.clone());
                if !positions.is_empty() {
                    scope
                        .borrow_mut()
                        .require_module_bindings(positions.clone(), index);
                }
                self.declare_function(statement, environment, scope)?;
            } else if nominal_item(statement).is_some() {
                self.execute_non_expression_statement(statement, environment.clone())?;
            }
        }
        for statement in statements {
            if let Stmt::Module {
                name,
                statements: Some(body),
                span,
                ..
            } = statement
            {
                if prepared.children.contains_key(name) {
                    return Err(RuntimeError::new(
                        format!("name `{name}` is already defined"),
                        *span,
                    ));
                }
                let existing = match environment.borrow().local_binding(name) {
                    Some(crate::value::Binding::Declaration(
                        crate::value::Declaration::Module(module),
                    )) => Some(module),
                    Some(_) => {
                        return Err(RuntimeError::new(
                            format!("name `{name}` is already defined"),
                            *span,
                        ));
                    }
                    None => None,
                };
                let (module, already_defined) = match existing {
                    Some(module) => {
                        module.public.borrow_mut().clear();
                        (module, true)
                    }
                    None => {
                        let members = Environment::named_module_child(environment.clone(), name);
                        (
                            Rc::new(ModuleValue {
                                name: name.clone(),
                                members,
                                public: RefCell::default(),
                            }),
                            false,
                        )
                    }
                };
                let child = self.prepare_module(body, &module.members)?;
                if !already_defined {
                    environment.borrow_mut().define(
                        name.clone(),
                        crate::value::Declaration::Module(module.clone()),
                        false,
                        None,
                    );
                }
                prepared.children.insert(name.clone(), (module, child));
            }
        }
        Ok(prepared)
    }

    pub(in crate::interpreter) fn link_module_imports(
        statements: &[Stmt],
        environment: &EnvironmentRef,
        module: Option<&ModuleValue>,
        prepared: &mut PreparedModule,
        resolved: &rils_frontend::analysis::ModuleImports,
    ) -> Result<(), RuntimeError> {
        for statement in statements {
            let public = statement.visibility().is_some_and(|v| v.is_public());
            if let Stmt::Use { imports: items, .. } = statement {
                for item in items {
                    let names = imports::link(item, environment, resolved, &mut prepared.linked)?;
                    if public && let Some(module) = module {
                        module.public.borrow_mut().extend(names);
                    }
                }
            } else if public && let Some(module) = module {
                module
                    .public
                    .borrow_mut()
                    .extend(public_names(statement, environment)?);
            }
            if let Stmt::Module {
                name,
                statements: Some(body),
                ..
            } = statement
                && let Some((module, child)) = prepared.children.get_mut(name)
            {
                Self::link_module_imports(body, &module.members, Some(module), child, resolved)?;
            }
        }
        Ok(())
    }

    pub(super) fn execute_module_item(
        &mut self,
        statement: &Stmt,
        environment: &EnvironmentRef,
        prepared: &mut PreparedModule,
    ) -> Result<Flow, RuntimeError> {
        if let Some(name) = nominal_item(statement) {
            // A preceding value binding may have overwritten the prepared declaration.
            if environment.borrow().get_declaration(name).is_none() {
                return Err(RuntimeError::new(
                    format!("name `{name}` is already defined"),
                    statement.span(),
                ));
            }
            return Ok(Flow::Value(Value::from(
                rils_execution::value::native_unit(),
            )));
        }
        match statement {
            Stmt::Module { name, .. } => match prepared.children.remove(name) {
                Some((module, child)) => self.initialize_module_body(statement, module, child),
                None => self.initialize_module(statement, environment),
            },
            Stmt::Let {
                kind: crate::ast::BindingKind::Const(_) | crate::ast::BindingKind::Static(_),
                ..
            }
            | Stmt::Function { .. } => Ok(Flow::Value(Value::from(
                rils_execution::value::native_unit(),
            ))),
            Stmt::Use { imports, .. } => {
                self.execute_imports(imports, environment, Some(&prepared.linked))
            }
            _ => self.execute_statement(statement, environment.clone()),
        }
    }

    pub(super) fn initialize_module(
        &mut self,
        statement: &Stmt,
        environment: &EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        let Stmt::Module {
            name,
            statements,
            span,
            ..
        } = statement
        else {
            unreachable!()
        };
        let Some(statements) = statements else {
            // In project mode, external `mod foo;` files are pre-mounted from `ModuleGraph`.
            if matches!(
                environment.borrow().local_binding(name),
                Some(crate::value::Binding::Declaration(
                    crate::value::Declaration::Module(_)
                ))
            ) {
                return Ok(Flow::Value(Value::from(
                    rils_execution::value::native_unit(),
                )));
            }
            return Err(RuntimeError::new(
                format!(
                    "external module `{name}` has not been loaded; use Engine::eval_file or an inline module"
                ),
                *span,
            ));
        };
        if environment.borrow().contains_local(name) {
            return Err(RuntimeError::new(
                format!("name `{name}` is already defined"),
                *span,
            ));
        }
        let module = Rc::new(ModuleValue {
            name: name.clone(),
            members: Environment::named_module_child(environment.clone(), name),
            public: RefCell::default(),
        });
        let mut child = self.prepare_module(statements, &module.members)?;
        Self::link_module_imports(
            statements,
            &module.members,
            Some(&module),
            &mut child,
            &Default::default(),
        )?;
        environment.borrow_mut().define(
            name.clone(),
            crate::value::Declaration::Module(module.clone()),
            false,
            None,
        );
        self.initialize_module_body(statement, module, child)
    }

    fn initialize_module_body(
        &mut self,
        statement: &Stmt,
        module: Rc<ModuleValue>,
        mut child: PreparedModule,
    ) -> Result<Flow, RuntimeError> {
        let Stmt::Module {
            statements: Some(statements),
            ..
        } = statement
        else {
            unreachable!()
        };
        self.run_statements(statements, module.members.clone(), Some(&mut child))?;
        for statement in statements {
            let names = public_names(statement, &module.members)?;
            module.public.borrow_mut().extend(names);
        }
        Ok(Flow::Value(Value::from(
            rils_execution::value::native_unit(),
        )))
    }
}
