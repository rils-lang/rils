//! Install a script function with the lexical scope of its declaration.
use super::*;

impl Interpreter {
    pub(super) fn declare_function(
        &mut self,
        statement: &Stmt,
        environment: &EnvironmentRef,
        signature_environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        let Stmt::Function {
            name,
            generic_parameters,
            parameters,
            return_type,
            body,
            ..
        } = statement
        else {
            unreachable!()
        };

        if environment.borrow().has_visible_reference() {
            return Err(RuntimeError::new(
                "functions cannot capture local references",
                body.span,
            ));
        }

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
        let function_body = Rc::new(body.clone());
        let semantic_expression_ids = self
            .semantic_expression_ids
            .as_ref()
            .map(|ids| Rc::new(ids.for_cloned_block(body, &function_body)));
        let semantic_pattern_ids = self
            .semantic_pattern_ids
            .as_ref()
            .map(|ids| Rc::new(ids.for_cloned_block(body, &function_body)));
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
            semantic_pattern_ids,
            typeck_results: self.typeck_results.clone(),
        }));
        let mut environment = environment.borrow_mut();
        environment.mark_captured_by_function();
        environment.define(name.clone(), function, false, None);
        Ok(Flow::Value(Value::from(
            rils_execution::value::native_unit(),
        )))
    }

    pub(in crate::interpreter) fn evaluate_closure(
        &mut self,
        expression: &Expr,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let Expr::Closure {
            is_move,
            parameters,
            return_type,
            body,
            span,
        } = expression
        else {
            unreachable!()
        };
        let is_move = *is_move;
        let span = *span;
        let free_variables = collect_closure_free_variables(parameters, body);
        let closure_env = Environment::child(environment.clone());

        for name in &free_variables {
            if environment.borrow().guard_ref(name).is_some() {
                return Err(RuntimeError::new(
                    "closures cannot capture local references",
                    body.span,
                ));
            }
            let Some(slot) = environment.borrow().slot(name) else {
                continue;
            };
            let (is_local, is_mutable, contains_ref) = {
                let guard = slot.borrow();
                (
                    guard.is_local(),
                    guard.is_mutable(),
                    guard.peek_raw().is_some_and(Value::contains_reference),
                )
            };
            if contains_ref {
                return Err(RuntimeError::new(
                    "closures cannot capture local references",
                    body.span,
                ));
            }
            if is_move && is_local {
                let value = super::evaluation::take_variable(&environment, name, body.span)?;
                closure_env
                    .borrow_mut()
                    .define(name.clone(), value, is_mutable, None);
            }
        }

        let inferred_signature = self
            .semantic_expression_ids
            .as_ref()
            .and_then(|ids| ids.get(expression))
            .and_then(|id| self.typeck_results.as_ref()?.expression_type(id))
            .and_then(|ty| {
                let resolved = expand_resolved_type(
                    &ty.substitute(&environment.borrow().type_bindings()),
                    &environment,
                    span,
                )
                .ok()?;
                match resolved {
                    Type::Function {
                        parameters,
                        return_type,
                    } => Some((parameters, *return_type)),
                    _ => None,
                }
            });

        let mut parameters = parameters.to_vec();
        for (index, parameter) in parameters.iter_mut().enumerate() {
            if let Some(annotation) = &parameter.type_annotation {
                parameter.type_annotation = Some(expand_source_type(
                    annotation,
                    &closure_env,
                    parameter.span,
                )?);
            } else if let Some((Some(inferred_params), _)) = &inferred_signature
                && let Some(inferred_ty) = inferred_params.get(index)
                && !matches!(inferred_ty, Type::Unknown)
            {
                parameter.type_annotation = Some(inferred_ty.clone());
            }
        }
        let return_type = if let Some(ty) = return_type {
            Some(expand_source_type(ty, &closure_env, body.span)?)
        } else if let Some((_, inferred_ret)) = inferred_signature
            && !matches!(inferred_ret, Type::Unknown)
        {
            Some(inferred_ret)
        } else {
            None
        };

        let function_body = Rc::new(body.clone());
        let semantic_expression_ids = self
            .semantic_expression_ids
            .as_ref()
            .map(|ids| Rc::new(ids.for_cloned_block(body, &function_body)));
        let semantic_pattern_ids = self
            .semantic_pattern_ids
            .as_ref()
            .map(|ids| Rc::new(ids.for_cloned_block(body, &function_body)));

        Ok(Value::from_callable(Rc::new(UserFunction {
            invocation: Default::default(),
            owner_type: None,
            owner_parameter_count: 0,
            name: "<closure>".into(),
            generic_parameters: Vec::new(),
            parameters,
            return_type,
            body: function_body,
            closure: closure_env,
            semantic_expression_ids,
            semantic_pattern_ids,
            typeck_results: self.typeck_results.clone(),
        })))
    }
}

fn collect_closure_free_variables(
    parameters: &[crate::ast::Parameter],
    body: &Block,
) -> Vec<String> {
    use std::collections::{BTreeSet, HashSet};

    struct Collector<'a> {
        bound: Vec<HashSet<&'a str>>,
        free: BTreeSet<String>,
    }

    impl<'a> Collector<'a> {
        fn is_bound(&self, name: &str) -> bool {
            self.bound.iter().rev().any(|scope| scope.contains(name))
        }

        fn record(&mut self, name: &str) {
            if !self.is_bound(name) {
                self.free.insert(name.to_owned());
            }
        }

        fn block(&mut self, block: &'a Block) {
            self.bound.push(HashSet::new());
            self.block_contents(block);
            self.bound.pop();
        }

        fn block_contents(&mut self, block: &'a Block) {
            for statement in &block.statements {
                self.statement(statement);
            }
        }

        fn bind_pattern(pattern: &'a crate::ast::Pattern, scope: &mut HashSet<&'a str>) {
            use crate::ast::Pattern;
            match pattern {
                Pattern::Binding { name, .. } => {
                    scope.insert(name.as_str());
                }
                Pattern::At { name, pattern, .. } => {
                    scope.insert(name.as_str());
                    Self::bind_pattern(pattern, scope);
                }
                Pattern::Or { patterns, .. } => {
                    for alt in patterns {
                        Self::bind_pattern(alt, scope);
                    }
                }
                Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
                    for element in elements {
                        Self::bind_pattern(element, scope);
                    }
                }
                Pattern::TupleVariant { fields, .. } => {
                    for field in fields {
                        Self::bind_pattern(field, scope);
                    }
                }
                Pattern::Record { fields, .. } => {
                    for (_, field) in fields {
                        Self::bind_pattern(field, scope);
                    }
                }
                Pattern::Wildcard { .. }
                | Pattern::Rest { .. }
                | Pattern::Literal { .. }
                | Pattern::Path { .. } => {}
            }
        }

        fn statement(&mut self, statement: &'a Stmt) {
            match statement {
                Stmt::Let {
                    pattern,
                    initializer,
                    else_branch,
                    ..
                } => {
                    self.expression(initializer);
                    if let Some(else_branch) = else_branch {
                        self.block(else_branch);
                    }
                    let mut names = HashSet::new();
                    Self::bind_pattern(pattern, &mut names);
                    self.bound.last_mut().unwrap().extend(names);
                }
                Stmt::Function {
                    name,
                    parameters,
                    body,
                    ..
                } => {
                    self.bound.last_mut().unwrap().insert(name.as_str());
                    let param_names = parameters.iter().map(|p| p.name.as_str()).collect();
                    self.bound.push(param_names);
                    self.block_contents(body);
                    self.bound.pop();
                }
                Stmt::While {
                    condition, body, ..
                } => {
                    self.expression(condition);
                    self.block(body);
                }
                Stmt::WhileLet {
                    pattern,
                    value,
                    body,
                    ..
                } => {
                    self.expression(value);
                    let mut scope = HashSet::new();
                    Self::bind_pattern(pattern, &mut scope);
                    self.bound.push(scope);
                    self.block_contents(body);
                    self.bound.pop();
                }
                Stmt::Loop { body, .. } => self.block(body),
                Stmt::For {
                    pattern,
                    iterable,
                    body,
                    ..
                } => {
                    self.expression(iterable);
                    let mut scope = HashSet::new();
                    Self::bind_pattern(pattern, &mut scope);
                    self.bound.push(scope);
                    self.block_contents(body);
                    self.bound.pop();
                }
                Stmt::Return { value, .. } | Stmt::Break { value, .. } => {
                    if let Some(value) = value {
                        self.expression(value);
                    }
                }
                Stmt::Expr { expression, .. } => self.expression(expression),
                Stmt::Continue { .. }
                | Stmt::Module { .. }
                | Stmt::Use { .. }
                | Stmt::Struct { .. }
                | Stmt::Enum { .. }
                | Stmt::TypeAlias { .. }
                | Stmt::Impl { .. }
                | Stmt::Trait { .. } => {}
            }
        }

        fn expression(&mut self, expression: &'a Expr) {
            match expression {
                Expr::Variable { name, .. } => self.record(name),
                Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                    if let [name] = segments.as_slice() {
                        self.record(name);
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
                } => self.expression(object),
                Expr::Index { object, index, .. }
                | Expr::Assign {
                    target: object,
                    value: index,
                    ..
                }
                | Expr::Binary {
                    left: object,
                    right: index,
                    ..
                }
                | Expr::Logical {
                    left: object,
                    right: index,
                    ..
                }
                | Expr::Range {
                    start: object,
                    end: index,
                    ..
                } => {
                    self.expression(object);
                    self.expression(index);
                }
                Expr::Call {
                    callee, arguments, ..
                } => {
                    self.expression(callee);
                    for argument in arguments {
                        self.expression(argument);
                    }
                }
                Expr::RecordLiteral { fields, .. } => {
                    for field in fields {
                        self.expression(&field.value);
                    }
                }
                Expr::Tuple { elements, .. } => {
                    for element in elements {
                        self.expression(element);
                    }
                }
                Expr::Array {
                    elements, repeat, ..
                } => {
                    for element in elements {
                        self.expression(element);
                    }
                    if let Some(repeat) = repeat {
                        self.expression(repeat);
                    }
                }
                Expr::If {
                    condition,
                    then_branch,
                    else_branch,
                    ..
                } => {
                    self.expression(condition);
                    self.block(then_branch);
                    if let Some(else_branch) = else_branch {
                        self.expression(else_branch);
                    }
                }
                Expr::IfLet {
                    pattern,
                    value,
                    then_branch,
                    else_branch,
                    ..
                } => {
                    self.expression(value);
                    let mut scope = HashSet::new();
                    Self::bind_pattern(pattern, &mut scope);
                    self.bound.push(scope);
                    self.block_contents(then_branch);
                    self.bound.pop();
                    if let Some(else_branch) = else_branch {
                        self.expression(else_branch);
                    }
                }
                Expr::Match { value, arms, .. } => {
                    self.expression(value);
                    for arm in arms {
                        let mut scope = HashSet::new();
                        Self::bind_pattern(&arm.pattern, &mut scope);
                        self.bound.push(scope);
                        if let Some(guard) = &arm.guard {
                            self.expression(guard);
                        }
                        self.expression(&arm.expression);
                        self.bound.pop();
                    }
                }
                Expr::Block(block) => self.block(block),
                Expr::Closure {
                    parameters, body, ..
                } => {
                    let param_names = parameters.iter().map(|p| p.name.as_str()).collect();
                    self.bound.push(param_names);
                    self.block_contents(body);
                    self.bound.pop();
                }
                Expr::Literal { .. } | Expr::QualifiedPath { .. } => {}
            }
        }
    }

    let initial_bound = parameters.iter().map(|p| p.name.as_str()).collect();
    let mut collector = Collector {
        bound: vec![initial_bound],
        free: BTreeSet::new(),
    };
    collector.block_contents(body);
    collector.free.into_iter().collect()
}
