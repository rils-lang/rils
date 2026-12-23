mod functions;
mod imports;
mod preparation;
use super::*;
pub(super) use preparation::PreparedModule;

mod implementations;

impl Interpreter {
    pub(super) fn execute_statements(
        &mut self,
        statements: &[Stmt],
        environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        self.prepare_aliases(statements, &environment)?;
        self.run_statements(statements, environment, None)
    }

    pub(super) fn run_statements(
        &mut self,
        statements: &[Stmt],
        environment: EnvironmentRef,
        mut prepared: Option<&mut PreparedModule>,
    ) -> Result<Flow, RuntimeError> {
        let mut result = Value::from(rils_execution::value::native_unit());
        for statement in statements {
            self.tick(statement_span(statement))?;
            let flow = match match prepared.as_deref_mut() {
                Some(module) => self.execute_module_item(statement, &environment, module),
                None => self.execute_statement(statement, environment.clone()),
            } {
                Ok(flow) => flow,
                Err(error) if error.message == CONTROL_FLOW_SIGNAL => {
                    if let Some(value) = self.pending_return.take() {
                        return Ok(Flow::Return(value));
                    }
                    if let Some(flow) = self.pending_loop_flow.take() {
                        return Ok(flow);
                    }
                    return Err(error);
                }
                Err(error) => return Err(error),
            };
            match flow {
                Flow::Value(value) => result = value,
                flow @ (Flow::Return(_) | Flow::Break(_) | Flow::Continue) => return Ok(flow),
            }
            if let Some(value) = self.pending_return.take() {
                return Ok(Flow::Return(value));
            }
            if let Some(flow) = self.pending_loop_flow.take() {
                return Ok(flow);
            }
            if let Some(results) = self.typeck_results.as_ref() {
                let def_spans = results.early_drops_after(statement.span());
                if !def_spans.is_empty() {
                    let env = environment.borrow();
                    for &def_span in def_spans {
                        env.clear_by_def_span(def_span);
                    }
                }
            }
        }
        Ok(Flow::Value(result))
    }

    pub(super) fn execute_statement(
        &mut self,
        statement: &Stmt,
        environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        stack::grow(|| self.execute_statement_inner(statement, environment))
    }

    fn execute_statement_inner(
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
            Stmt::Module { .. } => self.initialize_module(statement, &environment),
            Stmt::Use { imports, .. } => self.execute_imports(imports, &environment, None),
            Stmt::Let {
                pattern,
                type_annotation,
                initializer,
                else_branch,
                span,
                ..
            } => self.execute_let_statement(
                pattern,
                type_annotation.as_ref(),
                initializer,
                else_branch.as_ref(),
                *span,
                environment,
            ),
            Stmt::Function { .. } => self.declare_function(
                statement,
                &environment,
                Environment::child(environment.clone()),
            ),
            Stmt::Struct {
                name,
                attributes,
                generic_parameters,
                fields,
                span,
                ..
            } => {
                if environment.borrow().contains_local(name) {
                    return Err(RuntimeError::new(
                        format!("name `{name}` is already defined"),
                        *span,
                    ));
                }
                let fields = fields
                    .iter()
                    .map(|field| {
                        let mut field = field.field.clone();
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
            Stmt::WhileLet {
                pattern,
                value,
                body,
                span,
            } => self.execute_while_let_statement(pattern, value, body, *span, environment),
            Stmt::Loop { body, .. } => loop {
                match self.execute_block(body, environment.clone())? {
                    Flow::Value(_) | Flow::Continue => {}
                    returned @ Flow::Return(_) => return Ok(returned),
                    Flow::Break(value) => return Ok(Flow::Value(value)),
                }
            },
            Stmt::For {
                pattern,
                iterable,
                body,
                span,
                ..
            } => self.execute_for_statement(pattern, iterable, body, *span, environment),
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

    #[inline(never)]
    fn execute_let_statement(
        &mut self,
        pattern: &crate::ast::Pattern,
        type_annotation: Option<&Type>,
        initializer: &Expr,
        else_branch: Option<&Block>,
        span: Span,
        environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        let type_annotation = type_annotation
            .map(|ty| expand_source_type(ty, &environment, span))
            .transpose()?;
        let inferred_type = self
            .semantic_expression_ids
            .as_ref()
            .and_then(|ids| ids.get(initializer))
            .and_then(|id| self.typeck_results.as_ref()?.expression_type(id))
            .map(|ty| expand_resolved_type(ty, &environment, span))
            .transpose()?;
        let contextual_type = type_annotation.as_ref().or(inferred_type.as_ref());
        let value = self.evaluate(initializer, environment.clone())?;
        let label = pattern
            .simple_binding()
            .map(|(name, ..)| name)
            .unwrap_or("local binding");
        let mut value = apply_type_owned(type_annotation.as_ref(), value, span, label)?;
        if let Some(expected) = contextual_type {
            let context = crate::runtime_builtins::NativeOwnedContext::from_environment(
                &environment.borrow(),
            );
            value = context
                .storage()
                .apply_declared(value, expected)
                .map_err(|message| RuntimeError::new(message, span))?;
        }
        if else_branch.is_none()
            && let Some((name, name_span, mutable)) = pattern.simple_binding()
            && self.pattern_is_simple_binding(pattern)
        {
            if value.contains_reference() {
                if Rc::ptr_eq(&environment, &self.globals) {
                    return Err(RuntimeError::new(
                        "references cannot be stored in global bindings",
                        span,
                    ));
                }
                if environment.borrow().is_captured_by_function() {
                    return Err(RuntimeError::new(
                        "a reference cannot be introduced into a scope captured by a local function",
                        span,
                    ));
                }
            }
            let mut env = environment.borrow_mut();
            env.define(name.to_owned(), value, mutable, contextual_type.cloned());
            env.record_def_span(name_span, name);
            return Ok(Flow::Value(Value::from(
                rils_execution::value::native_unit(),
            )));
        }
        if let Some(bindings) = self.try_match_pattern(pattern, &value, &environment)? {
            drop(value);
            if bindings.iter().any(|(_, val)| val.contains_reference()) {
                if Rc::ptr_eq(&environment, &self.globals) {
                    return Err(RuntimeError::new(
                        "references cannot be stored in global bindings",
                        span,
                    ));
                }
                if environment.borrow().is_captured_by_function() {
                    return Err(RuntimeError::new(
                        "a reference cannot be introduced into a scope captured by a local function",
                        span,
                    ));
                }
            }
            let mut env = environment.borrow_mut();
            for (binding, val) in bindings {
                env.define(binding.name, val, binding.mutable, None);
            }
            evaluation::control::record_pattern_def_spans(pattern, &mut env);
            Ok(Flow::Value(Value::from(
                rils_execution::value::native_unit(),
            )))
        } else {
            drop(value);
            if let Some(else_branch) = else_branch {
                match self.execute_block(else_branch, environment)? {
                    Flow::Value(_) => Err(RuntimeError::new(
                        "`else` clause of `let...else` did not diverge",
                        else_branch.span,
                    )),
                    other => Ok(other),
                }
            } else {
                Err(RuntimeError::new(
                    "refutable pattern failed to match in local binding",
                    span,
                ))
            }
        }
    }

    #[inline(never)]
    fn execute_while_let_statement(
        &mut self,
        pattern: &crate::ast::Pattern,
        value: &Expr,
        body: &Block,
        span: Span,
        environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        loop {
            self.tick(span)?;
            let scrutinee = self.evaluate(value, environment.clone())?;
            let Some(bindings) = self.try_match_pattern(pattern, &scrutinee, &environment)? else {
                break;
            };
            let iteration_environment = Environment::child(environment.clone());
            {
                let mut env = iteration_environment.borrow_mut();
                for (binding, val) in bindings {
                    env.define(binding.name, val, binding.mutable, None);
                }
                evaluation::control::record_pattern_def_spans(pattern, &mut env);
            }
            drop(scrutinee);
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

    #[inline(never)]
    fn execute_for_statement(
        &mut self,
        pattern: &crate::ast::Pattern,
        iterable: &Expr,
        body: &Block,
        span: Span,
        environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        let value = self.evaluate(iterable, environment.clone())?;
        let target = Type::of_value(&value)
            .ok_or_else(|| RuntimeError::new("for-loop value has no runtime type", span))?;
        let method = Value::from_callable(Rc::new(TraitMethodSelector {
            target: Some(target),
            trait_name: Type::named("core::iter::IntoIterator"),
            method_name: "into_iter".into(),
            environment: environment.clone(),
        }));
        let iterator = self.call_owned(method, vec![value], span, environment.clone())?;
        let iterator_type = Type::of_value(&iterator)
            .ok_or_else(|| RuntimeError::new("for-loop value has no runtime type", span))?;
        if !type_implements_trait(&iterator_type, "core::iter::Iterator", &environment)
            && !crate::value::native_ops::has_registered_trait_methods(
                &iterator,
                &Type::named("core::iter::Iterator"),
            )
        {
            return Err(RuntimeError::new(
                format!("type `{iterator_type}` does not implement Iterator"),
                span,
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
        let receiver = Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, true)));
        let method = self.bind_qualified_trait_method(
            &TraitMethodSelector {
                target: Some(iterator_type),
                trait_name: Type::named("core::iter::Iterator"),
                method_name: "next".into(),
                environment: environment.clone(),
            },
            &receiver,
            span,
        )?;
        loop {
            self.tick(span)?;
            let next = self.call(method.clone(), &[], span)?;
            let (structs, enums) = loop_environment.borrow().visible_type_definitions();
            let item = rils_execution::value::dynamic_option::take_owned_with_definitions(
                next, &structs, &enums,
            )
            .map_err(|message| RuntimeError::new(message, span))?;
            let Some(item) = item else { break };

            let iteration_environment = Environment::child(loop_environment.clone());
            if let Some((binding, binding_span, mutable)) = pattern.simple_binding()
                && self.pattern_is_simple_binding(pattern)
            {
                let mut env = iteration_environment.borrow_mut();
                env.define(binding.to_owned(), item, mutable, None);
                env.record_def_span(binding_span, binding);
            } else {
                let Some(bindings) = self.try_match_pattern(pattern, &item, &loop_environment)?
                else {
                    return Err(RuntimeError::new(
                        "refutable pattern failed to match in for loop",
                        pattern.span(),
                    ));
                };
                {
                    let mut env = iteration_environment.borrow_mut();
                    for (binding, val) in bindings {
                        env.define(binding.name, val, binding.mutable, None);
                    }
                    evaluation::control::record_pattern_def_spans(pattern, &mut env);
                }
                drop(item);
            }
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
        Stmt::Let { pattern, .. } => {
            let mut names = Vec::new();
            pattern.for_each_binding(&mut |name, _, _| names.push(name.to_owned()));
            names
        }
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
                    let value = imports::resolve(import, environment, true)?;
                    names.extend(
                        imports::exports(value, false, environment, import.span)?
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
            && !module
                .members
                .borrow()
                .scoped_member_visible(segment, &caller.borrow())
        {
            return Err(RuntimeError::new(
                format!("module `{}` has no public member `{segment}`", module.name),
                span,
            ));
        }
        value = module
            .members
            .borrow()
            .local_binding(segment)
            .ok_or_else(|| {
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
    if let Some(binding) = environment
        .borrow()
        .inaccessible_module_let(&path.join("::"))
    {
        return Err(RuntimeError::new(
            format!("module binding `{binding}` is private to its defining module"),
            span,
        ));
    }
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
