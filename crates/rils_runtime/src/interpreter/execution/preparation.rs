//! Prepare nominal declarations in their defining scope before module initializers run.
use super::*;

#[derive(Default)]
pub(in crate::interpreter) struct PreparedModule {
    children: HashMap<String, (EnvironmentRef, PreparedModule)>,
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
        for statement in statements {
            if nominal_item(statement).is_some() {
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
                if environment.borrow().contains_local(name) || prepared.children.contains_key(name)
                {
                    return Err(RuntimeError::new(
                        format!("name `{name}` is already defined"),
                        *span,
                    ));
                }
                let members = Environment::named_module_child(environment.clone(), name);
                let child = self.prepare_module(body, &members)?;
                prepared.children.insert(name.clone(), (members, child));
            }
        }
        Ok(prepared)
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
            Stmt::Module { name, .. } => {
                self.initialize_module(statement, environment, prepared.children.remove(name))
            }
            Stmt::Use { imports, .. } => self.execute_imports(imports, environment, true),
            _ => self.execute_statement(statement, environment.clone()),
        }
    }

    pub(super) fn initialize_module(
        &mut self,
        statement: &Stmt,
        environment: &EnvironmentRef,
        prepared: Option<(EnvironmentRef, PreparedModule)>,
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
        if environment.borrow().contains_local(name) {
            return Err(RuntimeError::new(
                format!("name `{name}` is already defined"),
                *span,
            ));
        }
        let Some(statements) = statements else {
            return Err(RuntimeError::new(
                format!(
                    "external module `{name}` has not been loaded; use Engine::eval_file or an inline module"
                ),
                *span,
            ));
        };
        let (members, mut prepared) = match prepared {
            Some(scope) => scope,
            None => {
                let members = Environment::named_module_child(environment.clone(), name);
                let prepared = self.prepare_module(statements, &members)?;
                (members, prepared)
            }
        };
        self.run_statements(statements, members.clone(), Some(&mut prepared))?;
        let mut public = std::collections::HashSet::new();
        for statement in statements {
            public.extend(public_names(statement, &members)?);
        }
        environment.borrow_mut().define(
            name.clone(),
            crate::value::Declaration::Module(Rc::new(ModuleValue {
                name: name.clone(),
                members,
                public: RefCell::new(public),
            })),
            false,
            None,
        );
        Ok(Flow::Value(Value::from(
            rils_execution::value::native_unit(),
        )))
    }
}
