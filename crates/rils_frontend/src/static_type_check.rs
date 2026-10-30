use std::collections::{HashMap, HashSet};

use crate::{
    analysis::AnalysisDiagnostic,
    ast::{BinaryOp, Block, Expr, Program, Stmt, UnaryOp},
    semantic::ExpressionTypes,
    source::Span,
    types::{Type, merge_types},
};

mod builtin_requirements;
mod generics;
mod visibility;

pub(crate) fn analyze(
    program: &Program,
    expression_types: ExpressionTypes<'_>,
    source: crate::SourceId,
    host_type_resolutions: &crate::HostTypeResolutionResults,
    declarations: (&crate::semantic::DeclarationTypeResolver, &[String]),
    symbols: &[crate::analysis::SymbolOccurrence],
) -> StaticTypeAnalysis {
    Checker::new(
        program,
        expression_types,
        source,
        host_type_resolutions,
        declarations,
        symbols,
    )
    .run(program)
}

pub(crate) struct StaticTypeAnalysis {
    pub diagnostics: Vec<AnalysisDiagnostic>,
    pub generic_type_diagnostics: Vec<AnalysisDiagnostic>,
}

#[derive(Clone)]
struct Alias {
    parameters: Vec<String>,
    target: Type,
}

struct Checker<'a> {
    expression_types: ExpressionTypes<'a>,
    associated_items: HashMap<(String, String), Alias>,
    iterator_types: HashSet<String>,
    opaque_types: HashMap<String, bool>,
    generic_bounds: HashMap<String, Vec<Type>>,
    generic_type_diagnostics: Vec<AnalysisDiagnostic>,
    return_types: Vec<Option<Type>>,
    self_types: Vec<Option<Type>>,
    diagnostics: Vec<AnalysisDiagnostic>,
    host_types: crate::HostTypeResolutionView<'a>,
    declaration_types: crate::semantic::DeclarationTypeResolver,
    module_path: Vec<String>,
    value_bindings: HashSet<Span>,
}

impl<'a> Checker<'a> {
    fn syntax_type(&self, ty: &Type) -> Type {
        let ty = self.declaration_types.qualify_projections(
            &self.host_types.resolved_type(ty),
            &self.generic_bounds,
            &self.module_path,
        );
        self.declaration_types.resolve(&ty, &self.module_path)
    }

    fn new(
        program: &'a Program,
        expression_types: ExpressionTypes<'a>,
        source: crate::SourceId,
        host_type_resolutions: &'a crate::HostTypeResolutionResults,
        declarations: (&crate::semantic::DeclarationTypeResolver, &[String]),
        symbols: &[crate::analysis::SymbolOccurrence],
    ) -> Self {
        let mut checker = Self {
            expression_types,
            associated_items: HashMap::new(),
            iterator_types: HashSet::new(),
            opaque_types: HashMap::new(),
            generic_bounds: HashMap::new(),
            generic_type_diagnostics: Vec::new(),
            return_types: Vec::new(),
            self_types: Vec::new(),
            diagnostics: Vec::new(),
            host_types: crate::HostTypeResolutionView::new(program, source, host_type_resolutions),
            declaration_types: declarations.0.clone(),
            module_path: declarations.1.to_vec(),
            value_bindings: symbols
                .iter()
                .filter(|symbol| {
                    !symbol.is_definition
                        && matches!(
                            symbol.kind,
                            crate::analysis::SymbolKind::Variable
                                | crate::analysis::SymbolKind::Parameter
                        )
                })
                .map(|symbol| symbol.span)
                .collect(),
        };
        checker.collect_associated_items(&program.statements);
        checker.collect_opaque_types(&program.statements, &mut Vec::new());
        crate::semantic::collect_trait_implementations(
            &program.statements,
            &mut Vec::new(),
            "Iterator",
            &mut checker.iterator_types,
        );
        checker
    }

    fn run(mut self, program: &Program) -> StaticTypeAnalysis {
        self.statements(&program.statements);
        StaticTypeAnalysis {
            diagnostics: self.diagnostics,
            generic_type_diagnostics: self.generic_type_diagnostics,
        }
    }

    fn collect_associated_items(&mut self, statements: &[Stmt]) {
        for statement in statements {
            match statement {
                Stmt::Module {
                    statements: Some(statements),
                    ..
                } => self.collect_associated_items(statements),
                Stmt::Impl {
                    target: Type::Named { name, .. },
                    trait_name: Some(trait_name),
                    generic_parameters,
                    associated_types,
                    ..
                } if matches!(
                    trait_name.rsplit("::").next(),
                    Some("Iterator" | "IntoIterator")
                ) =>
                {
                    if let Some(item) = associated_types.iter().find(|item| item.name == "Item")
                        && let Some(value) = &item.value
                    {
                        self.associated_items.insert(
                            (
                                name.clone(),
                                trait_name.rsplit("::").next().unwrap().to_owned(),
                            ),
                            Alias {
                                parameters: generic_parameters
                                    .iter()
                                    .map(|parameter| parameter.name.clone())
                                    .collect(),
                                target: self.host_types.resolved_type(value),
                            },
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn collect_opaque_types(&mut self, statements: &[Stmt], path: &mut Vec<String>) {
        for statement in statements {
            match statement {
                Stmt::Module {
                    name,
                    statements: Some(children),
                    ..
                } => {
                    path.push(name.clone());
                    self.collect_opaque_types(children, path);
                    path.pop();
                }
                Stmt::Struct {
                    name, attributes, ..
                } => {
                    let opaque = crate::ast::has_compiler_internal_attribute(attributes);
                    path.push(name.clone());
                    self.opaque_types.insert(path.join("::"), opaque);
                    path.pop();
                    if path.is_empty() || opaque {
                        self.opaque_types.insert(name.clone(), opaque);
                    }
                }
                _ => {}
            }
        }
    }

    fn statements(&mut self, statements: &[Stmt]) {
        for statement in statements {
            self.statement(statement);
        }
    }

    fn statement(&mut self, statement: &Stmt) {
        let saved = self.generic_bounds.clone();
        match statement {
            Stmt::Function {
                generic_parameters, ..
            }
            | Stmt::Impl {
                generic_parameters, ..
            }
            | Stmt::Trait {
                generic_parameters, ..
            }
            | Stmt::TypeAlias {
                generic_parameters, ..
            }
            | Stmt::Struct {
                generic_parameters, ..
            }
            | Stmt::Enum {
                generic_parameters, ..
            } => {
                self.generic_bounds.extend(
                    generic_parameters
                        .iter()
                        .map(|parameter| (parameter.name.clone(), parameter.bounds.clone())),
                );
            }
            _ => {}
        }
        self.statement_inner(statement);
        self.generic_bounds = saved;
    }

    fn statement_inner(&mut self, statement: &Stmt) {
        self.check_statement_type_visibility(statement);
        match statement {
            Stmt::Module {
                name,
                statements: Some(statements),
                ..
            } => {
                self.module_path.push(name.clone());
                self.statements(statements);
                self.module_path.pop();
            }
            Stmt::Let {
                type_annotation: Some(expected),
                initializer,
                ..
            } => {
                self.expression(initializer);
                let expected = self.syntax_type(expected);
                self.expect(
                    &expected,
                    self.ty(initializer),
                    initializer.span(),
                    "initializer",
                );
            }
            Stmt::Let { initializer, .. } => self.expression(initializer),
            Stmt::Function {
                attributes,
                return_type,
                body,
                ..
            } => {
                if !crate::ast::has_compiler_internal_attribute(attributes) {
                    self.function(
                        return_type.as_ref().map(|ty| self.syntax_type(ty)),
                        body,
                        None,
                    );
                }
            }
            Stmt::Impl {
                target, methods, ..
            } => {
                for method in methods {
                    if crate::ast::has_compiler_internal_attribute(&method.attributes) {
                        continue;
                    }
                    let target = self.syntax_type(target);
                    let saved_module = self.module_path.clone();
                    if let Some(module) = &method.definition_module {
                        self.module_path = module.clone();
                    }
                    let saved = self.generic_bounds.clone();
                    self.generic_bounds.extend(
                        method
                            .generic_parameters
                            .iter()
                            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone())),
                    );
                    self.function(
                        method.return_type.as_ref().map(|ty| self.syntax_type(ty)),
                        &method.body,
                        Some(target),
                    );
                    self.generic_bounds = saved;
                    self.module_path = saved_module;
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                self.expression(condition);
                self.expect_bool(condition, "while condition");
                self.block(body);
            }
            Stmt::Loop { body, .. } => self.block(body),
            Stmt::For { iterable, body, .. } => {
                self.expression(iterable);
                self.block(body);
            }
            Stmt::Return { value, span } => {
                if let Some(value) = value {
                    self.expression(value);
                }
                if let Some(Some(expected)) = self.return_types.last().cloned() {
                    let actual = value.as_ref().map_or(Type::Unit, |value| self.ty(value));
                    self.expect(&expected, actual, *span, "return value");
                }
            }
            Stmt::Break { value, .. } => {
                if let Some(value) = value {
                    self.expression(value);
                }
            }
            Stmt::Expr { expression, .. } => self.expression(expression),
            Stmt::Module {
                statements: None, ..
            }
            | Stmt::Use { .. }
            | Stmt::Struct { .. }
            | Stmt::Enum { .. }
            | Stmt::TypeAlias { .. }
            | Stmt::Trait { .. }
            | Stmt::Continue { .. } => {}
        }
    }

    fn function(&mut self, return_type: Option<Type>, body: &Block, self_type: Option<Type>) {
        self.return_types.push(return_type.clone());
        self.self_types.push(self_type);
        self.block(body);
        if let Some(expected) = return_type.as_ref()
            && let Some(Stmt::Expr {
                expression,
                terminated: false,
            }) = body.statements.last()
        {
            self.expect(
                expected,
                self.ty(expression),
                expression.span(),
                "function result",
            );
        }
        self.self_types.pop();
        self.return_types.pop();
    }

    fn block(&mut self, block: &Block) {
        self.statements(&block.statements);
    }

    fn expression(&mut self, expression: &Expr) {
        self.check_builtin_requirements(expression, None);
        self.check_conditional_member(expression);
        if matches!(expression, Expr::GenericPath { .. }) {
            let result = match self.ty(expression) {
                Type::Function { return_type, .. } => *return_type,
                _ => Type::Unknown,
            };
            self.check_generic_call(expression, &[], &result);
        }
        if let Expr::Path { segments, span } | Expr::GenericPath { segments, span, .. } = expression
        {
            self.check_type_path_visibility(&segments.join("::"), *span);
        }
        match expression {
            Expr::Member { object, .. }
            | Expr::Borrow { target: object, .. }
            | Expr::Try {
                operand: object, ..
            } => self.expression(object),
            Expr::Index { object, index, .. } => {
                self.expression(object);
                self.expression(index);
                self.expect(
                    &Type::USIZE,
                    self.ty(index),
                    index.span(),
                    "collection index",
                );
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
                for pair in elements.windows(2) {
                    self.expect(
                        &self.ty(&pair[0]),
                        self.ty(&pair[1]),
                        pair[1].span(),
                        "array element",
                    );
                }
                if let Some(repeat) = repeat {
                    self.expression(repeat);
                    self.expect(
                        &Type::USIZE,
                        self.ty(repeat),
                        repeat.span(),
                        "array repeat count",
                    );
                }
            }
            Expr::RecordLiteral { path, fields, span } => {
                let qualified = path.join("::");
                self.check_type_path_visibility(&qualified, *span);
                let resolved = self.expand(&self.syntax_type(&Type::named(&qualified)));
                let opaque = if let Type::Named { name, .. } = resolved {
                    self.opaque_types.get(&name).copied().unwrap_or_else(|| {
                        !self.declaration_types.is_declared_type(&name)
                            && crate::standard_library::builtin_type_name(&name)
                                .and_then(rils_builtins::builtin)
                                .is_some_and(|declaration| declaration.opaque_native)
                    })
                } else {
                    false
                };
                if opaque {
                    self.diagnostic(
                        format!("cannot construct opaque type `{qualified}` from fields"),
                        *span,
                    );
                }
                for field in fields {
                    self.expression(&field.value);
                }
            }
            Expr::Assign {
                target,
                value,
                span,
            } => {
                self.expression(target);
                self.expression(value);
                self.expect(&self.ty(target), self.ty(value), *span, "assigned value");
            }
            Expr::Unary {
                operator,
                operand,
                span,
            } => {
                self.expression(operand);
                match operator {
                    UnaryOp::Not => self.expect_bool(operand, "operand of `!`"),
                    UnaryOp::Negate => {
                        let ty = self.ty(operand);
                        let signed = matches!(
                            ty,
                            Type::Integer(integer) if integer.is_signed()
                        ) || matches!(ty, Type::Float(_));
                        if !signed && !matches!(ty, Type::Unknown | Type::Variable(_)) {
                            self.diagnostic(
                                format!("operand of unary `-` must be numeric, found `{ty}`"),
                                *span,
                            );
                        }
                    }
                    UnaryOp::Dereference => {
                        let ty = self.ty(operand);
                        if !matches!(
                            ty,
                            Type::Reference { .. } | Type::Unknown | Type::Variable(_)
                        ) {
                            self.diagnostic(
                                format!("cannot dereference value of type `{ty}`"),
                                *span,
                            );
                        }
                    }
                }
            }
            Expr::Cast {
                operand,
                target,
                span,
            } => {
                self.expression(operand);
                let source = self.ty(operand);
                match (&source, target) {
                    (Type::Integer(source), Type::Integer(target))
                        if source.can_cast_losslessly_to(*target) => {}
                    (Type::Unknown | Type::IntegerVariable(_), Type::Integer(_)) => {}
                    _ => self.diagnostic(
                        format!("cannot losslessly cast `{source}` to `{target}`"),
                        *span,
                    ),
                }
            }
            Expr::Binary {
                left,
                operator,
                right,
                ..
            } => {
                self.expression(left);
                self.expression(right);
                let left_type = self.ty(left);
                let right_type = self.ty(right);
                let target = match &left_type {
                    Type::Variable(name) => self
                        .generic_bounds
                        .get(name)
                        .map(|bounds| Type::BoundVariable {
                            name: name.clone(),
                            bounds: bounds.iter().map(|bound| self.syntax_type(bound)).collect(),
                        })
                        .unwrap_or_else(|| left_type.clone()),
                    _ => self.declaration_types.resolve_canonical(&left_type),
                };
                let right_contract_type = match &target {
                    Type::BoundVariable { name, .. } => {
                        right_type.substitute(&HashMap::from([(name.clone(), target.clone())]))
                    }
                    _ => right_type.clone(),
                };
                let contract = rils_builtins::binary_operator_contract(*operator);
                let overloaded = contract.is_some_and(|(trait_name, _)| {
                    self.declaration_types.trait_obligation(
                        &target,
                        &Type::Named {
                            name: trait_name.into(),
                            arguments: vec![
                                self.declaration_types
                                    .resolve_canonical(&right_contract_type),
                            ],
                        },
                    ) == crate::semantic::TraitObligation::Satisfied
                });
                if let Some((trait_name, _)) = contract
                    && matches!(target, Type::Variable(_) | Type::BoundVariable { .. })
                    && !overloaded
                {
                    let message = format!(
                        "type `{target}` does not implement required trait `{trait_name}<{right_type}>` for operator"
                    );
                    self.generic_type_diagnostics
                        .push(AnalysisDiagnostic::error(message.clone(), left.span()));
                    self.diagnostic(message, left.span());
                } else if !overloaded && !binary_compatible(*operator, &left_type, &right_type) {
                    self.diagnostic(
                        format!("binary operator cannot combine `{left_type}` and `{right_type}`"),
                        right.span(),
                    );
                } else if let Some(trait_name) = rils_builtins::equality_contract(*operator) {
                    let required = Type::Named {
                        name: trait_name.into(),
                        arguments: vec![
                            self.declaration_types
                                .resolve_canonical(&right_contract_type),
                        ],
                    };
                    if !matches!(
                        target,
                        Type::Unknown
                            | Type::IntegerVariable(_)
                            | Type::FloatVariable(_)
                            | Type::IntegerInference(_)
                            | Type::FloatInference(_)
                    ) && !matches!(
                        right_contract_type,
                        Type::Unknown
                            | Type::IntegerVariable(_)
                            | Type::FloatVariable(_)
                            | Type::IntegerInference(_)
                            | Type::FloatInference(_)
                    ) && self.declaration_types.trait_obligation(&target, &required)
                        != crate::semantic::TraitObligation::Satisfied
                    {
                        let message = format!(
                            "type `{target}` does not implement required trait `{trait_name}<{right_type}>` for comparison"
                        );
                        self.generic_type_diagnostics
                            .push(AnalysisDiagnostic::error(message.clone(), left.span()));
                        self.diagnostic(message, left.span());
                    }
                } else if matches!(
                    operator,
                    BinaryOp::Less
                        | BinaryOp::LessEqual
                        | BinaryOp::Greater
                        | BinaryOp::GreaterEqual
                ) {
                    let assumptions = self
                        .generic_bounds
                        .iter()
                        .map(|(name, bounds)| {
                            (
                                name.clone(),
                                Type::BoundVariable {
                                    name: name.clone(),
                                    bounds: bounds
                                        .iter()
                                        .map(|bound| self.syntax_type(bound))
                                        .collect(),
                                },
                            )
                        })
                        .collect();
                    let actual = self
                        .declaration_types
                        .resolve_canonical(&left_type)
                        .substitute(&assumptions);
                    let required = Type::named("core::cmp::PartialOrd");
                    if !matches!(actual, Type::Unknown | Type::IntegerVariable(_))
                        && self.declaration_types.trait_obligation(&actual, &required)
                            != crate::semantic::TraitObligation::Satisfied
                    {
                        let message = format!(
                            "type `{actual}` does not implement required trait `PartialOrd` for comparison"
                        );
                        self.generic_type_diagnostics
                            .push(AnalysisDiagnostic::error(message.clone(), left.span()));
                        self.diagnostic(message, left.span());
                    }
                }
            }
            Expr::Logical { left, right, .. } => {
                self.expression(left);
                self.expression(right);
                self.expect_bool(left, "logical operand");
                self.expect_bool(right, "logical operand");
            }
            Expr::Range { start, end, .. } => {
                self.expression(start);
                self.expression(end);
                let start_type = self.ty(start);
                let end_type = self.ty(end);
                if !start_type.is_integer() || start_type != end_type {
                    self.diagnostic(
                        format!(
                            "range bounds must have the same integer type, found `{start_type}` and `{end_type}`"
                        ),
                        start.span().merge(end.span()),
                    );
                }
            }
            Expr::Call {
                callee,
                arguments,
                span,
            } => {
                self.expression(callee);
                self.check_generic_call(callee, arguments, &self.ty(expression));
                self.check_builtin_requirements(callee, Some((arguments, self.ty(expression))));
                for argument in arguments {
                    self.expression(argument);
                }
                if arguments.is_empty()
                    && !span.source.is_generated()
                    && let Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } =
                        callee.as_ref()
                    && let Some((member, path)) = segments.split_last()
                    && let Type::Named { name, .. } = self
                        .declaration_types
                        .associated_owner(&Type::named(path.join("::")), &self.module_path)
                    && !self.declaration_types.is_declared_type(&name)
                    && let Some(owner) = crate::standard_library::builtin_type_name(&name)
                    && crate::standard_library::empty_native_self_factory_symbol(owner, member)
                        .is_some()
                    && matches!(&self.ty(expression), ty @ Type::Named { name, .. }
                        if crate::standard_library::builtin_type_name(name) == Some(owner)
                            && !ty.is_type_witness())
                {
                    self.diagnostic(
                        format!("cannot infer the type arguments of `{owner}::{member}()`; add a type annotation or explicit type arguments"),
                        *span,
                    );
                }
                if let Expr::Member { object, name, .. } = callee.as_ref()
                    && rils_builtins::integer_method(name).is_some()
                {
                    let receiver = self.ty(object);
                    if !matches!(
                        receiver,
                        Type::Integer(_) | Type::IntegerVariable(_) | Type::Unknown
                    ) && rils_builtins::float_method(name).is_none()
                    {
                        self.diagnostic(
                            format!("integer intrinsic `{name}` is not available on `{receiver}`"),
                            *span,
                        );
                        return;
                    }
                }
                if let Expr::Member { object, name, .. } = callee.as_ref()
                    && rils_builtins::float_method(name).is_some()
                {
                    let receiver = self.ty(object);
                    if !matches!(
                        receiver,
                        Type::Float(_) | Type::FloatVariable(_) | Type::Unknown
                    ) && rils_builtins::integer_method(name).is_none()
                    {
                        self.diagnostic(
                            format!("float intrinsic `{name}` is not available on `{receiver}`"),
                            *span,
                        );
                        return;
                    }
                }
                if self.check_builtin_member_call(callee, arguments, *span) {
                    return;
                }
                if let Expr::GenericPath {
                    segments,
                    arguments: type_arguments,
                    ..
                } = callee.as_ref()
                    && let Some((member, owner)) = segments.split_last()
                    && let Some(owner) =
                        crate::standard_library::builtin_type_name(&owner.join("::"))
                    && let Some(declaration) = rils_builtins::builtin(owner)
                    && crate::standard_library::builtin_associated_function_signature(owner, member)
                        .is_some()
                    && declaration.type_parameters.len() != type_arguments.len()
                {
                    self.diagnostic(
                        format!(
                            "`{owner}` expects {} type arguments, found {}",
                            declaration.type_parameters.len(),
                            type_arguments.len()
                        ),
                        callee.span(),
                    );
                    return;
                }
                let Type::Function {
                    parameters: Some(parameters),
                    ..
                } = self.ty(callee)
                else {
                    return;
                };
                if parameters.len() != arguments.len() {
                    self.diagnostic(
                        format!(
                            "function expects {} arguments, found {}",
                            parameters.len(),
                            arguments.len()
                        ),
                        *span,
                    );
                    return;
                }
                let mut bindings = HashMap::new();
                for (expected, argument) in parameters.iter().zip(arguments) {
                    let expected = self.expand(expected);
                    let actual = self.expand(&self.ty(argument));
                    if let Err(message) =
                        crate::types::infer_generic_arguments(&expected, &actual, &mut bindings)
                    {
                        self.diagnostic(message, argument.span());
                    }
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(condition);
                self.expect_bool(condition, "if condition");
                self.block(then_branch);
                if let Some(else_branch) = else_branch {
                    self.expression(else_branch);
                    if let Some(Stmt::Expr {
                        expression: then_value,
                        terminated: false,
                    }) = then_branch.statements.last()
                    {
                        self.expect(
                            &self.ty(then_value),
                            self.ty(else_branch),
                            else_branch.span(),
                            "if branch",
                        );
                    }
                }
            }
            Expr::Match { value, arms, .. } => {
                self.expression(value);
                let mut first = None;
                for arm in arms {
                    self.expression(&arm.expression);
                    if let Some(expected) = &first {
                        self.expect(
                            expected,
                            self.ty(&arm.expression),
                            arm.expression.span(),
                            "match arm",
                        );
                    } else {
                        first = Some(self.ty(&arm.expression));
                    }
                }
            }
            Expr::Block(block) => self.block(block),
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                span,
                ..
            } => {
                let target = self.syntax_type(target);
                let required = self.syntax_type(&Type::Named {
                    name: trait_name.clone(),
                    arguments: trait_arguments.clone(),
                });
                let required = self
                    .declaration_types
                    .trait_instance(&target, &required)
                    .unwrap_or(required);
                if matches!(&required, Type::Named { arguments, .. } if !arguments.is_empty())
                    && !span.source.is_generated()
                    && target.is_concrete_type()
                    && required.is_concrete_type()
                    && self.declaration_types.trait_obligation(&target, &required)
                        == crate::semantic::TraitObligation::Unsatisfied
                {
                    let message =
                        format!("type `{target}` does not implement required trait `{required}`");
                    self.generic_type_diagnostics
                        .push(AnalysisDiagnostic::error(message.clone(), *span));
                    self.diagnostic(message, *span);
                }
            }
            Expr::Literal { .. }
            | Expr::Variable { .. }
            | Expr::Path { .. }
            | Expr::GenericPath { .. } => {}
        }
    }

    fn check_builtin_member_call(&mut self, callee: &Expr, arguments: &[Expr], span: Span) -> bool {
        let Expr::Member { object, name, .. } = callee else {
            return false;
        };
        if crate::standard_library::unsupported_sequence_member(&self.ty(object), name) {
            self.diagnostic(
                format!("method `{name}` is not available on arrays or slices"),
                span,
            );
            return true;
        }
        if crate::standard_library::builtin_receiver_mode(&self.ty(object), name).is_none() {
            return false;
        }
        let Type::Function {
            parameters: Some(parameters),
            ..
        } = self.ty(callee)
        else {
            return false;
        };
        if parameters.len() != arguments.len() {
            self.diagnostic(
                format!(
                    "method expects {} arguments, found {}",
                    parameters.len(),
                    arguments.len()
                ),
                span,
            );
            return true;
        }
        for (expected, argument) in parameters.iter().zip(arguments) {
            self.expect(expected, self.ty(argument), argument.span(), "argument");
        }
        true
    }

    fn expect_bool(&mut self, expression: &Expr, subject: &str) {
        self.expect(&Type::Bool, self.ty(expression), expression.span(), subject);
    }

    fn expect(&mut self, expected: &Type, actual: Type, span: Span, subject: &str) {
        let expected = self.expand(&self.declaration_types.resolve_canonical(expected));
        let actual = self.expand(&self.declaration_types.resolve_canonical(&actual));
        // BoundVariable and Variable refer to the same lexical parameter. Its
        // constraints have already selected the projection's trait identity.
        let variables = self
            .generic_bounds
            .keys()
            .map(|name| (name.clone(), Type::Variable(name.clone())))
            .collect();
        if merge_types(
            &expected.substitute(&variables),
            &actual.substitute(&variables),
        )
        .is_none()
        {
            self.diagnostic(
                format!("{subject} expects `{expected}`, found `{actual}`"),
                span,
            );
        }
    }

    fn expand(&self, ty: &Type) -> Type {
        let (name, arguments) = match ty {
            Type::Associated {
                base,
                trait_name: Some(trait_name),
                name,
                arguments,
                ..
            } if trait_name == "IntoIterator" && name == "Item" && arguments.is_empty() => {
                let base = self.expand(base);
                if let Type::Named { name, arguments } = &base {
                    for source_trait in ["IntoIterator", "Iterator"] {
                        if let Some(alias) = self
                            .associated_items
                            .get(&(name.clone(), source_trait.to_owned()))
                        {
                            let substitutions = alias
                                .parameters
                                .iter()
                                .cloned()
                                .zip(arguments.iter().cloned())
                                .collect::<HashMap<_, _>>();
                            return self.expand(&alias.target.substitute(&substitutions));
                        }
                    }
                }
                if let Some(item) = crate::standard_library::builtin_iterator_item_type(&base) {
                    return item;
                }
                if let Some(item) = crate::standard_library::builtin_into_iterator_item_type(&base)
                {
                    return item;
                }
                return ty.clone();
            }
            Type::Associated {
                base,
                trait_name: Some(trait_name),
                name,
                arguments,
                ..
            } if trait_name == "IntoIterator" && name == "IntoIter" && arguments.is_empty() => {
                let base = self.expand(base);
                if let Type::Named { name, .. } = &base
                    && (self.iterator_types.contains(name)
                        || rils_builtins::builtin(name).is_some_and(|definition| {
                            crate::standard_library::builtin_declares_trait(definition, "Iterator")
                        }))
                {
                    return base;
                }
                return ty.clone();
            }
            Type::Option(inner) => return Type::Option(Box::new(self.expand(inner))),
            Type::Result(ok, error) => {
                return Type::Result(Box::new(self.expand(ok)), Box::new(self.expand(error)));
            }
            Type::Tuple(elements) => {
                return Type::Tuple(
                    elements
                        .iter()
                        .map(|element| self.expand(element))
                        .collect(),
                );
            }
            Type::Array { element, length } => {
                return Type::Array {
                    element: Box::new(self.expand(element)),
                    length: *length,
                };
            }
            Type::Reference { mutable, inner } => {
                return Type::Reference {
                    mutable: *mutable,
                    inner: Box::new(self.expand(inner)),
                };
            }
            Type::Named { name, arguments } => (name, arguments),
            _ => return ty.clone(),
        };
        if name == "Self"
            && arguments.is_empty()
            && let Some(Some(self_type)) = self.self_types.last()
        {
            return self_type.clone();
        }
        Type::Named {
            name: crate::standard_library::builtin_type_name(name)
                .unwrap_or(name)
                .into(),
            arguments: arguments
                .iter()
                .map(|argument| self.expand(argument))
                .collect(),
        }
    }

    fn ty(&self, expression: &Expr) -> Type {
        self.expression_types
            .get(expression)
            .cloned()
            .unwrap_or(Type::Unknown)
    }

    fn diagnostic(&mut self, message: impl Into<String>, span: Span) {
        self.diagnostics
            .push(AnalysisDiagnostic::error(message, span));
    }
}

fn binary_compatible(operator: BinaryOp, left: &Type, right: &Type) -> bool {
    if matches!(left, Type::Unknown | Type::Variable(_))
        || matches!(right, Type::Unknown | Type::Variable(_))
        || matches!(operator, BinaryOp::Equal | BinaryOp::NotEqual)
    {
        return true;
    }
    if matches!(
        operator,
        BinaryOp::Less | BinaryOp::LessEqual | BinaryOp::Greater | BinaryOp::GreaterEqual
    ) {
        return merge_types(left, right).is_some();
    }
    (left == right && left.is_numeric())
        || (operator == BinaryOp::Add && left == &Type::String && right == &Type::String)
}
