mod imports;
use super::*;

mod implementations;

impl Interpreter {
    pub(super) fn execute_statements(
        &mut self,
        statements: &[Stmt],
        environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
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
        let mut result = Value::from(rils_execution::value::native_unit());
        for statement in statements {
            self.tick(statement_span(statement))?;
            match self.execute_statement(statement, environment.clone())? {
                Flow::Value(value) => result = value,
                flow @ (Flow::Return(_) | Flow::Break(_) | Flow::Continue) => return Ok(flow),
            }
            if let Some(value) = self.pending_return.take() {
                return Ok(Flow::Return(value));
            }
            if let Some(flow) = self.pending_loop_flow.take() {
                return Ok(flow);
            }
        }
        Ok(Flow::Value(result))
    }

    pub(super) fn execute_statement(
        &mut self,
        statement: &Stmt,
        environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        match statement {
            Stmt::Return { value, span } => {
                if self.function_depth == 0 {
                    return Err(RuntimeError::new(
                        "`return` can only be used inside a function",
                        *span,
                    ));
                }
                let value = value
                    .as_ref()
                    .map(|expression| self.evaluate(expression, environment))
                    .transpose()?
                    .unwrap_or(Value::from(rils_execution::value::native_unit()));
                Ok(Flow::Return(value))
            }
            Stmt::Expr {
                expression,
                terminated,
            } => {
                let value = self.evaluate(expression, environment)?;
                Ok(Flow::Value(if *terminated {
                    Value::from(rils_execution::value::native_unit())
                } else {
                    value
                }))
            }
            _ => self.execute_non_expression_statement(statement, environment),
        }
    }

    fn execute_non_expression_statement(
        &mut self,
        statement: &Stmt,
        environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        match statement {
            Stmt::Module {
                name,
                statements,
                span,
                ..
            } => {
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
                let members = Environment::named_module_child(environment.clone(), name);
                self.execute_statements(statements, members.clone())?;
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
            Stmt::Use { imports, .. } => {
                for import in imports {
                    if import.kind == crate::ast::UseImportKind::Glob {
                        let value = resolve_visible_path(&import.path, &environment, import.span)?;
                        let values = imports::exports(value, &environment, import.span)?;
                        if let Some((name, _)) = values.iter().find(|(name, value)| {
                            let scope = environment.borrow();
                            scope.contains_local(name)
                                && !scope.binding(name).is_some_and(|existing| {
                                    imports::same_function(&existing, value)
                                })
                        }) {
                            return Err(RuntimeError::new(
                                format!("name `{name}` is already defined"),
                                import.span,
                            ));
                        }
                        for (name, value) in values {
                            if environment.borrow().contains_local(&name) {
                                continue;
                            }
                            environment.borrow_mut().define(name, value, false, None);
                        }
                        continue;
                    }
                    let value = resolve_visible_path(&import.path, &environment, import.span)?;
                    let name = import.binding_name().expect("single import").to_owned();
                    if environment.borrow().contains_local(&name) {
                        return Err(RuntimeError::new(
                            format!("name `{name}` is already defined"),
                            import.span,
                        ));
                    }
                    environment.borrow_mut().define(name, value, false, None);
                }
                Ok(Flow::Value(Value::from(
                    rils_execution::value::native_unit(),
                )))
            }
            Stmt::Let {
                name,
                mutable,
                type_annotation,
                initializer,
                span,
                ..
            } => {
                let type_annotation = type_annotation
                    .as_ref()
                    .map(|ty| expand_source_type(ty, &environment, *span))
                    .transpose()?;
                let inferred_type = self
                    .semantic_expression_ids
                    .as_ref()
                    .and_then(|ids| ids.get(initializer))
                    .and_then(|id| self.typeck_results.as_ref()?.expression_type(id))
                    .map(|ty| expand_resolved_type(ty, &environment, *span))
                    .transpose()?;
                let contextual_type = type_annotation.as_ref().or(inferred_type.as_ref());
                let value = self.evaluate(initializer, environment.clone())?;
                if value.contains_reference() {
                    if Rc::ptr_eq(&environment, &self.globals) {
                        return Err(RuntimeError::new(
                            "references cannot be stored in global bindings",
                            *span,
                        ));
                    }
                    if environment.borrow().is_captured_by_function() {
                        return Err(RuntimeError::new(
                            "a reference cannot be introduced into a scope captured by a local function",
                            *span,
                        ));
                    }
                }
                let mut value = apply_type_owned(type_annotation.as_ref(), value, *span, name)?;
                if let Some(expected) = contextual_type {
                    let context = crate::runtime_builtins::NativeOwnedContext::from_environment(
                        &environment.borrow(),
                    );
                    value = context
                        .storage()
                        .apply_declared(value, expected)
                        .map_err(|message| RuntimeError::new(message, *span))?;
                }
                environment
                    .borrow_mut()
                    .define(name.clone(), value, *mutable, type_annotation);
                Ok(Flow::Value(Value::from(
                    rils_execution::value::native_unit(),
                )))
            }
            Stmt::Function {
                name,
                generic_parameters,
                parameters,
                return_type,
                body,
                ..
            } => {
                if environment.borrow().has_visible_reference() {
                    return Err(RuntimeError::new(
                        "functions cannot capture local references",
                        body.span,
                    ));
                }
                let signature_environment = Environment::child(environment.clone());
                signature_environment
                    .borrow_mut()
                    .set_generic_bounds(generic_parameters);
                let mut parameters = parameters.clone();
                for parameter in &mut parameters {
                    if let Some(annotation) = &parameter.type_annotation {
                        parameter.type_annotation = Some(expand_source_type(
                            annotation,
                            &signature_environment,
                            parameter.span,
                        )?);
                    }
                }
                let return_type = return_type
                    .as_ref()
                    .map(|ty| expand_source_type(ty, &signature_environment, body.span))
                    .transpose()?;
                let function_body = body.clone();
                let semantic_expression_ids = self
                    .semantic_expression_ids
                    .as_ref()
                    .map(|ids| ids.for_cloned_block(body, &function_body));
                let function = Value::from_callable(Rc::new(UserFunction {
                    invocation: Default::default(),
                    owner_type: None,
                    owner_parameter_count: 0,
                    name: name.clone(),
                    generic_parameters: generic_parameters.clone(),
                    parameters,
                    return_type,
                    body: function_body,
                    closure: signature_environment,
                    semantic_expression_ids,
                    typeck_results: self.typeck_results.clone(),
                }));
                let mut environment = environment.borrow_mut();
                environment.mark_captured_by_function();
                environment.define(name.clone(), function, false, None);
                Ok(Flow::Value(Value::from(
                    rils_execution::value::native_unit(),
                )))
            }
            Stmt::Struct {
                name,
                attributes,
                generic_parameters,
                fields,
                span,
                ..
            } => {
                let existing = environment.borrow().get_declaration(name);
                let shadows_builtin = matches!(&existing, Some(crate::value::Declaration::StructType(definition))
                    if definition.opaque_native
                        && definition.fields.is_empty()
                        && rils_builtins::builtin(name).is_some_and(|builtin| builtin.opaque_native));
                if environment.borrow().contains_local(name) && !shadows_builtin {
                    return Err(RuntimeError::new(
                        format!("name `{name}` is already defined"),
                        *span,
                    ));
                }
                let fields = fields
                    .iter()
                    .map(|field| {
                        let mut field = field.clone();
                        field.type_annotation =
                            expand_source_type(&field.type_annotation, &environment, field.span)?;
                        Ok(field)
                    })
                    .collect::<Result<Vec<_>, RuntimeError>>()?;
                let declaration_name = environment.borrow().qualified_type_name(name);
                let declared_traits = environment
                    .borrow()
                    .declared_value_traits(&declaration_name);
                self.pending_value_traits.extend(
                    declared_traits
                        .iter()
                        .map(|trait_name| (declaration_name.clone(), trait_name.clone())),
                );
                let definition = StructType {
                    field_indices: Default::default(),
                    name: declaration_name,
                    opaque_native: crate::ast::has_compiler_internal_attribute(attributes),
                    generic_parameters: generic_parameters.clone(),
                    fields,
                    methods: Default::default(),
                    trait_methods: Default::default(),
                    copy_policy: RefCell::new(environment.borrow().copy_policy()),
                    trait_instances: Default::default(),
                    implemented_traits: RefCell::new(declared_traits),
                    associated_types: Default::default(),
                };
                environment.borrow_mut().define(
                    name.clone(),
                    crate::value::Declaration::StructType(Rc::new(definition)),
                    false,
                    None,
                );
                Ok(Flow::Value(Value::from(
                    rils_execution::value::native_unit(),
                )))
            }
            Stmt::Enum {
                name,
                generic_parameters,
                variants,
                span,
                ..
            } => {
                if environment.borrow().contains_local(name) {
                    return Err(RuntimeError::new(
                        format!("name `{name}` is already defined"),
                        *span,
                    ));
                }
                let variants = variants
                    .iter()
                    .map(|variant| match variant {
                        EnumVariant::Unit { .. } => Ok(variant.clone()),
                        EnumVariant::Tuple { name, fields, span } => Ok(EnumVariant::Tuple {
                            name: name.clone(),
                            fields: fields
                                .iter()
                                .map(|field| expand_source_type(field, &environment, *span))
                                .collect::<Result<Vec<_>, _>>()?,
                            span: *span,
                        }),
                        EnumVariant::Record { name, fields, span } => Ok(EnumVariant::Record {
                            name: name.clone(),
                            fields: fields
                                .iter()
                                .map(|field| {
                                    let mut field = field.clone();
                                    field.type_annotation = expand_source_type(
                                        &field.type_annotation,
                                        &environment,
                                        field.span,
                                    )?;
                                    Ok(field)
                                })
                                .collect::<Result<Vec<_>, RuntimeError>>()?,
                            span: *span,
                        }),
                    })
                    .collect::<Result<Vec<_>, RuntimeError>>()?;
                let declaration_name = environment.borrow().qualified_type_name(name);
                let declared_traits = environment
                    .borrow()
                    .declared_value_traits(&declaration_name);
                self.pending_value_traits.extend(
                    declared_traits
                        .iter()
                        .map(|trait_name| (declaration_name.clone(), trait_name.clone())),
                );
                let definition = EnumType {
                    host_definition: None,
                    name: declaration_name,
                    generic_parameters: generic_parameters.clone(),
                    variants,
                    methods: Default::default(),
                    trait_methods: Default::default(),
                    copy_policy: RefCell::new(environment.borrow().copy_policy()),
                    trait_instances: Default::default(),
                    implemented_traits: RefCell::new(declared_traits),
                    associated_types: Default::default(),
                };
                environment.borrow_mut().define(
                    name.clone(),
                    crate::value::Declaration::EnumType(Rc::new(definition)),
                    false,
                    None,
                );
                Ok(Flow::Value(Value::from(
                    rils_execution::value::native_unit(),
                )))
            }
            Stmt::TypeAlias { .. } => Ok(Flow::Value(Value::from(
                rils_execution::value::native_unit(),
            ))),
            Stmt::Trait {
                name,
                generic_parameters,
                bounds,
                associated_types,
                methods,
                span,
                ..
            } => {
                if environment.borrow().contains_local(name) {
                    return Err(RuntimeError::new(
                        format!("name `{name}` is already defined"),
                        *span,
                    ));
                }
                for method in methods {
                    if let Some(self_index) = method
                        .parameters
                        .iter()
                        .position(|parameter| parameter.name == "self")
                        && self_index != 0
                    {
                        return Err(RuntimeError::new(
                            "`self` must be the first trait method parameter",
                            method.span,
                        ));
                    }
                }
                let associated_types = associated_types
                    .iter()
                    .map(|associated| {
                        let mut associated = associated.clone();
                        associated.value = associated
                            .value
                            .as_ref()
                            .map(|value| expand_source_type(value, &environment, associated.span))
                            .transpose()?;
                        Ok(associated)
                    })
                    .collect::<Result<Vec<_>, RuntimeError>>()?;
                let methods = methods
                    .iter()
                    .map(|method| {
                        let mut method = method.clone();
                        for parameter in &mut method.parameters {
                            if let Some(annotation) = &parameter.type_annotation {
                                parameter.type_annotation = Some(expand_source_type(
                                    annotation,
                                    &environment,
                                    parameter.span,
                                )?);
                            }
                        }
                        method.return_type = method
                            .return_type
                            .as_ref()
                            .map(|value| expand_source_type(value, &environment, method.span))
                            .transpose()?;
                        Ok(method)
                    })
                    .collect::<Result<Vec<_>, RuntimeError>>()?;
                let declaration_name = environment.borrow().qualified_type_name(name);
                let bounds = bounds
                    .iter()
                    .map(|bound| environment.borrow().resolve_declaration_type(bound))
                    .collect();
                environment.borrow_mut().define(
                    name.clone(),
                    crate::value::Declaration::TraitType(Rc::new(TraitType {
                        name: declaration_name,
                        generic_parameters: generic_parameters.clone(),
                        bounds,
                        associated_types,
                        methods,
                    })),
                    false,
                    None,
                );
                Ok(Flow::Value(Value::from(
                    rils_execution::value::native_unit(),
                )))
            }
            Stmt::Impl { .. } => self.execute_implementation(statement, environment),
            Stmt::While {
                condition,
                body,
                span,
            } => {
                while {
                    let value = self.evaluate(condition, environment.clone())?;
                    self.condition_value(&value, *span)?
                } {
                    match self.execute_block(body, environment.clone())? {
                        Flow::Value(_) => {}
                        returned @ Flow::Return(_) => return Ok(returned),
                        Flow::Break(value) => return Ok(Flow::Value(value)),
                        Flow::Continue => continue,
                    }
                }
                Ok(Flow::Value(Value::from(
                    rils_execution::value::native_unit(),
                )))
            }
            Stmt::Loop { body, .. } => loop {
                match self.execute_block(body, environment.clone())? {
                    Flow::Value(_) | Flow::Continue => {}
                    returned @ Flow::Return(_) => return Ok(returned),
                    Flow::Break(value) => return Ok(Flow::Value(value)),
                }
            },
            Stmt::For {
                binding,
                iterable,
                body,
                span,
                ..
            } => {
                let value = self.evaluate(iterable, environment.clone())?;
                let target = Type::of_value(&value).ok_or_else(|| {
                    RuntimeError::new("for-loop value has no runtime type", *span)
                })?;
                let method = Value::from_callable(Rc::new(TraitMethodSelector {
                    target: Some(target),
                    trait_name: Type::named("core::iter::IntoIterator"),
                    method_name: "into_iter".into(),
                    environment: environment.clone(),
                }));
                let iterator = self.call_owned(method, vec![value], *span, environment.clone())?;
                let iterator_type = Type::of_value(&iterator).ok_or_else(|| {
                    RuntimeError::new("for-loop value has no runtime type", *span)
                })?;
                if !type_implements_trait(&iterator_type, "core::iter::Iterator", &environment)
                    && !crate::value::native_ops::has_registered_trait_methods(
                        &iterator,
                        &Type::named("core::iter::Iterator"),
                    )
                {
                    return Err(RuntimeError::new(
                        format!("type `{iterator_type}` does not implement Iterator"),
                        *span,
                    ));
                }

                let loop_environment = Environment::child(environment.clone());
                let iterator_name = "#rils_for_iterator";
                loop_environment.borrow_mut().define(
                    iterator_name,
                    iterator,
                    true,
                    Some(iterator_type.clone()),
                );
                let slot = loop_environment
                    .borrow()
                    .slot(iterator_name)
                    .expect("for-loop iterator slot exists");
                let receiver =
                    Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, true)));
                let method = self.bind_qualified_trait_method(
                    &TraitMethodSelector {
                        target: Some(iterator_type),
                        trait_name: Type::named("core::iter::Iterator"),
                        method_name: "next".into(),
                        environment: environment.clone(),
                    },
                    &receiver,
                    *span,
                )?;
                loop {
                    self.tick(*span)?;
                    let next = self.call(method.clone(), &[], *span)?;
                    let (structs, enums) = loop_environment.borrow().visible_type_definitions();
                    let item = rils_execution::value::dynamic_option::take_owned_with_definitions(
                        next, &structs, &enums,
                    )
                    .map_err(|message| RuntimeError::new(message, *span))?;
                    let Some(item) = item else { break };

                    let iteration_environment = Environment::child(loop_environment.clone());
                    iteration_environment
                        .borrow_mut()
                        .define(binding.clone(), item, false, None);
                    match self.execute_block(body, iteration_environment)? {
                        Flow::Value(_) => {}
                        returned @ Flow::Return(_) => return Ok(returned),
                        Flow::Break(value) => return Ok(Flow::Value(value)),
                        Flow::Continue => continue,
                    }
                }
                Ok(Flow::Value(Value::from(
                    rils_execution::value::native_unit(),
                )))
            }
            Stmt::Return { .. } | Stmt::Expr { .. } => {
                unreachable!("return and expression statements use the fast path")
            }
            Stmt::Break { value, span } => {
                let value = value
                    .as_ref()
                    .map(|expression| self.evaluate(expression, environment))
                    .transpose()?
                    .unwrap_or(Value::from(rils_execution::value::native_unit()));
                if value.contains_reference() {
                    return Err(RuntimeError::new(
                        "references cannot escape a loop through `break`",
                        *span,
                    ));
                }
                Ok(Flow::Break(value))
            }
            Stmt::Continue { .. } => Ok(Flow::Continue),
        }
    }
}

pub(super) fn public_names(
    statement: &Stmt,
    environment: &EnvironmentRef,
) -> Result<Vec<String>, RuntimeError> {
    if !statement
        .visibility()
        .is_some_and(|visibility| visibility.is_public())
    {
        return Ok(Vec::new());
    }
    Ok(match statement {
        Stmt::Function { name, .. }
        | Stmt::Struct { name, .. }
        | Stmt::Enum { name, .. }
        | Stmt::TypeAlias { name, .. }
        | Stmt::Trait { name, .. }
        | Stmt::Module { name, .. } => vec![name.clone()],
        Stmt::Use { imports, .. } => {
            let mut names = Vec::new();
            for import in imports {
                if let Some(name) = import.binding_name() {
                    names.push(name.to_owned());
                } else {
                    let value = resolve_visible_path(&import.path, environment, import.span)?;
                    names.extend(
                        imports::exports(value, environment, import.span)?
                            .into_iter()
                            .map(|(name, _)| name),
                    );
                }
            }
            names
        }
        _ => Vec::new(),
    })
}

pub(super) fn resolve_visible_path(
    path: &[String],
    environment: &EnvironmentRef,
    span: Span,
) -> Result<crate::value::Binding, RuntimeError> {
    let caller = environment.clone();
    let (environment, path) = anchored_environment(path, environment, span)?;
    let Some((first, rest)) = path.split_first() else {
        return Err(RuntimeError::new("empty path", span));
    };
    let mut value = environment
        .borrow()
        .binding(first)
        .ok_or_else(|| RuntimeError::new(format!("undefined name `{first}`"), span))?;
    let mut owner_environment = environment.clone();
    for segment in rest {
        if let crate::value::Binding::Declaration(crate::value::Declaration::EnumType(definition)) =
            &value
            && definition
                .variants
                .iter()
                .any(|variant| enum_variant_name(variant) == segment)
        {
            value = Value::from_callable(Rc::new(VariantConstructor {
                type_definition: definition.clone(),
                variant: segment.clone(),
                environment: owner_environment.clone(),
            }))
            .into();
            continue;
        }
        let crate::value::Binding::Declaration(crate::value::Declaration::Module(module)) = value
        else {
            return Err(RuntimeError::new(
                format!("`{segment}` cannot be selected from {}", value.type_name()),
                span,
            ));
        };
        if !module.public.borrow().contains(segment)
            && !Environment::is_within(&caller, &module.members)
        {
            return Err(RuntimeError::new(
                format!("module `{}` has no public member `{segment}`", module.name),
                span,
            ));
        }
        value = module.members.borrow().binding(segment).ok_or_else(|| {
            RuntimeError::new(
                format!("module `{}` is missing member `{segment}`", module.name),
                span,
            )
        })?;
        owner_environment = module.members.clone();
    }
    Ok(value)
}

pub(super) fn resolve_visible_declaration(
    path: &[String],
    environment: &EnvironmentRef,
    span: Span,
) -> Result<crate::value::Declaration, RuntimeError> {
    resolve_visible_path(path, environment, span)?
        .into_declaration()
        .ok_or_else(|| RuntimeError::new("path does not name a declaration", span))
}

pub(super) fn anchored_environment<'a>(
    path: &'a [String],
    environment: &EnvironmentRef,
    span: Span,
) -> Result<(EnvironmentRef, &'a [String]), RuntimeError> {
    let mut target = environment.clone();
    let mut index = 0;
    while let Some(segment) = path.get(index) {
        match segment.as_str() {
            "crate" => {
                target = Environment::root(environment);
                index += 1;
            }
            "self" => {
                target = Environment::current_module(environment)
                    .unwrap_or_else(|| Environment::root(environment));
                index += 1;
            }
            "super" => {
                target = Environment::parent_module(&target).ok_or_else(|| {
                    RuntimeError::new("`super` cannot escape the crate root", span)
                })?;
                index += 1;
            }
            _ => break,
        }
    }
    Ok((target, &path[index..]))
}
