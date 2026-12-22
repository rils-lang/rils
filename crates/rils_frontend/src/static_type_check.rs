use std::collections::{HashMap, HashSet};

use crate::{
    analysis::AnalysisDiagnostic,
    ast::{BinaryOp, Block, Expr, Program, Stmt, UnaryOp},
    semantic::ExpressionTypes,
    source::Span,
    types::{Type, merge_types},
};

mod builtin_requirements;
mod constructors;
mod generics;
mod operators;
mod type_defaults;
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
    pub visibility_diagnostics: Vec<AnalysisDiagnostic>,
    pub generic_type_diagnostics: Vec<AnalysisDiagnostic>,
}

struct Checker<'a> {
    expression_types: ExpressionTypes<'a>,
    opaque_types: HashMap<String, bool>,
    generic_bounds: HashMap<String, Vec<Type>>,
    generic_type_diagnostics: Vec<AnalysisDiagnostic>,
    return_types: Vec<Option<Type>>,
    derived_origins: HashSet<Span>,
    self_types: Vec<Option<Type>>,
    diagnostics: Vec<AnalysisDiagnostic>,
    visibility_diagnostics: Vec<AnalysisDiagnostic>,
    host_types: crate::HostTypeResolutionView<'a>,
    declaration_types: crate::semantic::DeclarationTypeResolver,
    module_path: Vec<String>,
    value_bindings: HashSet<Span>,
    function_bindings: crate::semantic::FunctionReferences,
    loop_breaks: Vec<Option<Vec<(Type, Span)>>>,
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
            opaque_types: HashMap::new(),
            generic_bounds: HashMap::new(),
            generic_type_diagnostics: Vec::new(),
            return_types: Vec::new(),
            derived_origins: declarations.0.derived_source_origins(),
            self_types: Vec::new(),
            diagnostics: Vec::new(),
            visibility_diagnostics: Vec::new(),
            host_types: crate::HostTypeResolutionView::new(program, source, host_type_resolutions),
            declaration_types: declarations.0.clone(),
            module_path: declarations.1.to_vec(),
            value_bindings: symbols
                .iter()
                .filter(|symbol| {
                    !symbol.is_definition
                        && symbol.definition_span.is_some()
                        && matches!(
                            symbol.kind,
                            crate::analysis::SymbolKind::Variable
                                | crate::analysis::SymbolKind::Parameter
                        )
                })
                .map(|symbol| symbol.span)
                .collect(),
            function_bindings: crate::semantic::FunctionReferences::new(symbols),
            loop_breaks: Vec::new(),
        };
        checker.collect_opaque_types(&program.statements, &mut Vec::new());
        checker
    }

    fn run(mut self, program: &Program) -> StaticTypeAnalysis {
        self.statements(&program.statements);
        StaticTypeAnalysis {
            diagnostics: self.diagnostics,
            visibility_diagnostics: self.visibility_diagnostics,
            generic_type_diagnostics: self.generic_type_diagnostics,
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
            self.declaration_types
                .collect_function_definition(statement, &self.module_path);
        }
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
        self.check_parameter_defaults(statement);
        self.statement_inner(statement);
        self.generic_bounds = saved;
    }

    fn statement_inner(&mut self, statement: &Stmt) {
        self.check_statement_type_visibility(statement);
        match statement {
            Stmt::Use {
                imports,
                visibility,
                ..
            } => {
                let scope = visibility.is_explicit().then(|| {
                    self.declaration_types.packages.binding(
                        visibility,
                        &self.module_path,
                        statement.span().source,
                    )
                });
                for import in imports {
                    if let Some(path) = self.declaration_types.inaccessible_import_path(
                        &import.path.join("::"),
                        &self.module_path,
                        scope
                            .as_ref()
                            .filter(|_| import.kind == crate::ast::UseImportKind::Single),
                    ) {
                        self.visibility_error(
                            format!("import path `{path}` is private"),
                            import.span,
                        );
                    }
                }
            }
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
                pattern,
                type_annotation,
                initializer,
                else_branch,
                ..
            } => {
                self.check_pattern_fields(pattern);
                self.expression(initializer);
                if let Some(expected) = type_annotation {
                    let expected = self.syntax_type(expected);
                    self.expect(
                        &expected,
                        self.ty(initializer),
                        initializer.span(),
                        "initializer",
                    );
                }
                if let Some(else_branch) = else_branch {
                    self.block(else_branch);
                }
            }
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
                self.check_loop(body);
            }
            Stmt::WhileLet {
                pattern,
                value,
                body,
                ..
            } => {
                self.check_pattern_fields(pattern);
                self.expression(value);
                self.check_loop(body);
            }
            Stmt::Loop { body, .. } => {
                self.check_loop(body);
            }
            Stmt::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                self.check_pattern_fields(pattern);
                self.expression(iterable);
                self.check_loop(body);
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
            Stmt::Break { value, span } => {
                if let Some(value) = value {
                    self.expression(value);
                }
                let actual = value.as_ref().map_or(Type::Unit, |value| self.ty(value));
                let break_span = value.as_ref().map_or(*span, Expr::span);
                if let Some(Some(breaks)) = self.loop_breaks.last_mut() {
                    breaks.push((actual, break_span));
                }
            }
            Stmt::Expr { expression, .. } => self.expression(expression),
            Stmt::Module {
                statements: None, ..
            }
            | Stmt::Struct { .. }
            | Stmt::Enum { .. }
            | Stmt::TypeAlias { .. }
            | Stmt::Trait { .. }
            | Stmt::Continue { .. } => {}
        }
    }

    fn check_loop(&mut self, body: &Block) -> Vec<(Type, Span)> {
        self.loop_breaks.push(Some(Vec::new()));
        self.block(body);
        let breaks = self.loop_breaks.pop().flatten().unwrap_or_default();
        if let Some((first, _)) = breaks.first() {
            let mut expected = first.clone();
            for (actual, span) in breaks.iter().skip(1) {
                if let Some(merged) = merge_types(&expected, actual) {
                    expected = merged;
                } else {
                    self.expect(&expected, actual.clone(), *span, "loop break value");
                }
            }
        }
        breaks
    }

    fn function(&mut self, return_type: Option<Type>, body: &Block, self_type: Option<Type>) {
        let saved_loops = std::mem::take(&mut self.loop_breaks);
        self.return_types.push(return_type.clone());
        self.self_types.push(self_type);
        match body.statements.split_last() {
            Some((
                Stmt::Loop {
                    body: loop_body, ..
                },
                prefix,
            )) => {
                self.statements(prefix);
                let breaks = self.check_loop(loop_body);
                if let Some(expected) = return_type.as_ref() {
                    for (actual, span) in breaks {
                        self.expect(expected, actual, span, "function result");
                    }
                }
            }
            _ => {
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
            }
        }
        self.self_types.pop();
        self.return_types.pop();
        self.loop_breaks = saved_loops;
    }

    fn block(&mut self, block: &Block) {
        self.statements(&block.statements);
    }

    fn expression(&mut self, expression: &Expr) {
        self.expression_with_call_arguments(expression, None, None);
    }

    fn expression_with_call_arguments(
        &mut self,
        expression: &Expr,
        arguments: Option<&[Expr]>,
        call_result: Option<&Type>,
    ) {
        self.check_constructor_application(expression);
        self.check_builtin_requirements(expression, None);
        self.check_conditional_member(expression, arguments, call_result);
        if matches!(expression, Expr::GenericPath { .. }) {
            let result = match self.ty(expression) {
                Type::Function { return_type, .. } => *return_type,
                _ => Type::Unknown,
            };
            self.check_generic_call(expression, &[], &result);
        }
        if let Expr::Path { segments, span } = expression {
            self.check_type_path_visibility(&segments.join("::"), *span);
            self.check_function_path_visibility(&segments.join("::"), *span);
            self.check_inherent_associated_method_access(
                segments,
                &[],
                segments.last().map_or(*span, |member| {
                    crate::analysis::member_name_span(*span, member)
                }),
            );
        } else if let Expr::GenericPath {
            segments,
            owner_arguments,
            member_span,
            span,
            ..
        } = expression
        {
            self.check_type_path_visibility(&segments.join("::"), *span);
            self.check_function_path_visibility(&segments.join("::"), *span);
            self.check_inherent_associated_method_access(segments, owner_arguments, *member_span);
        }
        if let Expr::Variable { name, span } = expression
            && !self.value_bindings.contains(span)
        {
            self.check_function_path_visibility(name, *span);
        }
        match expression {
            Expr::Member {
                object,
                name,
                arguments: type_arguments,
                span,
            } => {
                if let Expr::Index {
                    object: indexed,
                    index,
                    ..
                } = object.as_ref()
                    && matches!(self.ty(object), Type::Slice(_))
                {
                    self.check_index_expression(object, indexed, index, true);
                } else {
                    self.expression(object);
                }
                for ty in type_arguments {
                    self.check_type_visibility(ty, *span);
                    if let Some(error) = self
                        .declaration_types
                        .type_application_error(ty, &self.module_path)
                    {
                        self.diagnostic(error, *span);
                    }
                }
                let object_type = self.ty(object);
                let member_span = crate::analysis::member_name_span(*span, name);
                if arguments.is_some() {
                    self.check_inherent_method_access(&object_type, name, member_span);
                } else {
                    self.check_field_access(&object_type, name, member_span);
                }
                if let Some(owner) = crate::standard_library::builtin_owner_name(&object_type)
                    && let Some(member) = rils_builtins::builtin_member(owner, name)
                    && !crate::standard_library::builtin_member_receiver_available(
                        &object_type,
                        member,
                    )
                {
                    self.diagnostic(format!("method `{name}` requires an owned receiver"), *span);
                }
            }
            Expr::Borrow {
                mutable,
                target: object,
                ..
            } => {
                if !*mutable
                    && let Expr::Unary {
                        operator: UnaryOp::Dereference,
                        operand,
                        ..
                    } = object.as_ref()
                {
                    let inner_ty = self.ty(operand);
                    if !matches!(inner_ty, Type::Reference { .. })
                        && matches!(
                            self.declaration_types.deref_target(&inner_ty),
                            Some(Type::Str | Type::Slice(_))
                        )
                    {
                        self.expression(operand);
                        return;
                    }
                }
                if let Expr::Index {
                    object: indexed,
                    index,
                    ..
                } = object.as_ref()
                    && matches!(self.ty(object), Type::Slice(_))
                {
                    self.check_index_expression(object, indexed, index, true);
                    return;
                }
                self.expression(object);
            }
            Expr::Try {
                operand: object,
                span,
            } => {
                self.expression(object);
                if self.return_types.is_empty() {
                    let diagnostic = AnalysisDiagnostic::error(
                        "the `?` operator can only be used inside a function",
                        *span,
                    );
                    self.generic_type_diagnostics.push(diagnostic.clone());
                    self.diagnostics.push(diagnostic);
                    return;
                }
                let operand_ty = self.declaration_types.resolve_canonical(&self.ty(object));
                let return_ty = self
                    .return_types
                    .last()
                    .and_then(|entry| entry.as_ref())
                    .map(|ty| self.declaration_types.resolve_canonical(ty));
                match operand_ty {
                    Type::Result(_, err_in) => match return_ty {
                        Some(Type::Result(_, err_out)) => {
                            let err_in = self.declaration_types.resolve_canonical(&err_in);
                            let err_out = self.declaration_types.resolve_canonical(&err_out);
                            let both_known = !matches!(
                                err_in,
                                Type::Unknown | Type::IntegerInference(_) | Type::FloatInference(_)
                            ) && !matches!(
                                err_out,
                                Type::Unknown | Type::IntegerInference(_) | Type::FloatInference(_)
                            );
                            if both_known && err_in != err_out {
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
                                let check_in = err_in.substitute(&assumptions);
                                let check_out = err_out.substitute(&assumptions);
                                let required = Type::Named {
                                    name: "core::convert::From".into(),
                                    arguments: vec![check_in],
                                };
                                if self
                                    .declaration_types
                                    .trait_obligation(&check_out, &required)
                                    != crate::semantic::TraitObligation::Satisfied
                                {
                                    let diagnostic = AnalysisDiagnostic::error(
                                        format!(
                                            "`?` cannot convert error type `{err_in}` into `{err_out}` (`{err_out}` does not implement `From<{err_in}>`)"
                                        ),
                                        *span,
                                    );
                                    self.generic_type_diagnostics.push(diagnostic.clone());
                                    self.diagnostics.push(diagnostic);
                                }
                            }
                        }
                        Some(other)
                            if !matches!(
                                other,
                                Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
                            ) =>
                        {
                            let diagnostic = AnalysisDiagnostic::error(
                                format!(
                                    "the `?` operator can only be used on `Result` in a function that returns `Result`, found return type `{other}`"
                                ),
                                *span,
                            );
                            self.generic_type_diagnostics.push(diagnostic.clone());
                            self.diagnostics.push(diagnostic);
                        }
                        _ => {}
                    },
                    Type::Option(_) => match return_ty {
                        Some(Type::Option(_)) | None => {}
                        Some(other)
                            if !matches!(
                                other,
                                Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
                            ) =>
                        {
                            let diagnostic = AnalysisDiagnostic::error(
                                format!(
                                    "the `?` operator can only be used on `Option` in a function that returns `Option`, found return type `{other}`"
                                ),
                                *span,
                            );
                            self.generic_type_diagnostics.push(diagnostic.clone());
                            self.diagnostics.push(diagnostic);
                        }
                        _ => {}
                    },
                    Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. } => {}
                    other => {
                        let diagnostic = AnalysisDiagnostic::error(
                            format!(
                                "the `?` operator can only be applied to `Result` or `Option`, found `{other}`"
                            ),
                            *span,
                        );
                        self.generic_type_diagnostics.push(diagnostic.clone());
                        self.diagnostics.push(diagnostic);
                    }
                }
            }
            Expr::Index { object, index, .. } => {
                self.check_index_expression(expression, object, index, false);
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
                if elements.len() > 1 {
                    let expected_element = match self.ty(expression) {
                        Type::Array { element, .. } => Some(*element),
                        _ => None,
                    };
                    if let Some(expected) = expected_element
                        && expected != Type::Unknown
                    {
                        for element in elements {
                            self.expect(
                                &expected,
                                self.ty(element),
                                element.span(),
                                "array element",
                            );
                        }
                    } else {
                        for pair in elements.windows(2) {
                            self.expect(
                                &self.ty(&pair[0]),
                                self.ty(&pair[1]),
                                pair[1].span(),
                                "array element",
                            );
                        }
                    }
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
                let owner = self.ty(expression);
                for field in fields {
                    self.check_field_access(&owner, &field.name, field.name_span);
                    self.expression(&field.value);
                }
                if !opaque {
                    self.check_record_fields(&qualified, fields, &owner, *span);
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
                    UnaryOp::Not | UnaryOp::Negate => self.check_unary(*operator, operand, *span),
                    UnaryOp::Dereference => {
                        let ty = self.ty(operand);
                        let unsized_target = match &ty {
                            Type::Reference { inner, .. }
                                if matches!(inner.as_ref(), Type::Str | Type::Slice(_)) =>
                            {
                                Some(inner.as_ref().clone())
                            }
                            other => self
                                .declaration_types
                                .deref_target(other)
                                .filter(|target| matches!(target, Type::Str | Type::Slice(_))),
                        };
                        if let Some(unsized_ty) = unsized_target {
                            self.diagnostic(
                                format!("cannot dereference unsized type `{unsized_ty}`"),
                                *span,
                            );
                        } else if !matches!(
                            ty,
                            Type::Reference { .. } | Type::Unknown | Type::Variable(_)
                        ) && self.declaration_types.deref_target(&ty).is_none()
                        {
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
                self.check_binary(left, *operator, right);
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
                let supported = crate::standard_library::syntax_constructor_type(
                    "range",
                    &[start_type.clone(), end_type.clone()],
                )
                .zip(crate::standard_library::syntax_constructor("range"))
                .is_some_and(|(ty, (owner, _))| {
                    crate::standard_library::builtin_instance_supported(owner, &ty)
                });
                if !supported {
                    self.diagnostic(
                        format!(
                            "range bounds do not match a declared native instance, found `{start_type}` and `{end_type}`"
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
                let call_ty = self.ty(expression);
                self.expression_with_call_arguments(callee, Some(arguments), Some(&call_ty));
                self.check_generic_call(callee, arguments, &call_ty);
                self.check_builtin_requirements(callee, Some((arguments, call_ty)));
                for argument in arguments {
                    self.expression(argument);
                }
                if self.check_variant_call(callee, arguments, &self.ty(expression), *span) {
                    return;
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
                        && !self.has_non_primitive_member(&receiver, name)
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
                        && !self.has_non_primitive_member(&receiver, name)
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
                    owner_arguments: type_arguments,
                    ..
                } = callee.as_ref()
                    && !type_arguments.is_empty()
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
                    if !crate::control_flow::block_diverges(then_branch)
                        && !crate::control_flow::expression_diverges(else_branch)
                    {
                        let then_branch_type = match then_branch.statements.last() {
                            Some(Stmt::Expr {
                                expression: then_value,
                                terminated: false,
                            }) => Some((self.ty(then_value), then_value.span())),
                            None
                            | Some(
                                Stmt::Expr {
                                    terminated: true, ..
                                }
                                | Stmt::Let { .. }
                                | Stmt::While { .. }
                                | Stmt::WhileLet { .. }
                                | Stmt::For { .. },
                            ) => Some((Type::Unit, then_branch.span)),
                            _ => None,
                        };
                        if let Some((then_type, then_span)) = then_branch_type {
                            let merged = self.ty(expression);
                            if merged != Type::Unknown {
                                self.expect(&merged, then_type, then_span, "if branch");
                                self.expect(
                                    &merged,
                                    self.ty(else_branch),
                                    else_branch.span(),
                                    "if branch",
                                );
                            } else {
                                self.expect(
                                    &then_type,
                                    self.ty(else_branch),
                                    else_branch.span(),
                                    "if branch",
                                );
                            }
                        }
                    }
                }
            }
            Expr::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
                ..
            } => {
                self.check_pattern_fields(pattern);
                self.expression(value);
                self.block(then_branch);
                if let Some(else_branch) = else_branch {
                    self.expression(else_branch);
                    if !crate::control_flow::block_diverges(then_branch)
                        && !crate::control_flow::expression_diverges(else_branch)
                    {
                        let then_branch_type = match then_branch.statements.last() {
                            Some(Stmt::Expr {
                                expression: then_value,
                                terminated: false,
                            }) => Some((self.ty(then_value), then_value.span())),
                            None
                            | Some(
                                Stmt::Expr {
                                    terminated: true, ..
                                }
                                | Stmt::Let { .. }
                                | Stmt::While { .. }
                                | Stmt::WhileLet { .. }
                                | Stmt::For { .. },
                            ) => Some((Type::Unit, then_branch.span)),
                            _ => None,
                        };
                        if let Some((then_type, then_span)) = then_branch_type {
                            let merged = self.ty(expression);
                            if merged != Type::Unknown {
                                self.expect(&merged, then_type, then_span, "if branch");
                                self.expect(
                                    &merged,
                                    self.ty(else_branch),
                                    else_branch.span(),
                                    "if branch",
                                );
                            } else {
                                self.expect(
                                    &then_type,
                                    self.ty(else_branch),
                                    else_branch.span(),
                                    "if branch",
                                );
                            }
                        }
                    }
                }
            }
            Expr::Match { value, arms, .. } => {
                self.expression(value);
                let merged = self.ty(expression);
                let mut first = None;
                for arm in arms {
                    self.check_pattern_fields(&arm.pattern);
                    if let Some(guard) = &arm.guard {
                        self.expression(guard);
                        self.expect(&Type::Bool, self.ty(guard), guard.span(), "match guard");
                    }
                    self.expression(&arm.expression);
                    if crate::control_flow::expression_diverges(&arm.expression) {
                        continue;
                    }
                    if merged != Type::Unknown {
                        self.expect(
                            &merged,
                            self.ty(&arm.expression),
                            arm.expression.span(),
                            "match arm",
                        );
                    } else if let Some(expected) = &first {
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
            Expr::Closure {
                parameters,
                return_type,
                body,
                span,
                ..
            } => {
                for parameter in parameters {
                    if let Some(ty) = &parameter.type_annotation {
                        self.check_type_visibility(ty, parameter.span);
                    }
                }
                if let Some(ret) = return_type {
                    self.check_type_visibility(ret, *span);
                }
                let effective_return = return_type.clone().or_else(|| match self.ty(expression) {
                    Type::Function { return_type, .. } if *return_type != Type::Unknown => {
                        Some(*return_type)
                    }
                    _ => None,
                });
                self.function(effective_return, body, None);
            }
            Expr::Block(block) => self.block(block),
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                member,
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
                // Quoted derive bodies share the originating declaration's span.
                // Their obligations are diagnosed at the actual field types.
                if !span.source.is_generated()
                    && !self.derived_origins.contains(span)
                    && target.is_concrete_type()
                    && required.is_concrete_type()
                {
                    if self.declaration_types.trait_obligation(&target, &required)
                        == crate::semantic::TraitObligation::Unsatisfied
                    {
                        let message = format!(
                            "type `{target}` does not implement required trait `{required}`"
                        );
                        self.generic_type_diagnostics
                            .push(AnalysisDiagnostic::error(message.clone(), *span));
                        self.diagnostic(message, *span);
                    } else if let Type::Named { name, .. } = &required
                        && crate::standard_library::builtin_trait_name(name) == Some("Iterator")
                        && let Some(message) = crate::standard_library::iterator_native_method_error(
                            &self.declaration_types,
                            &target,
                            member,
                        )
                    {
                        self.generic_type_diagnostics
                            .push(AnalysisDiagnostic::error(message.clone(), *span));
                        self.diagnostic(message, *span);
                    }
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
        let mut bindings = HashMap::new();
        for (expected, argument) in parameters.iter().zip(arguments) {
            let expected = expected.substitute(&bindings);
            let actual = self.ty(argument);
            let expected_expanded =
                self.expand(&self.declaration_types.resolve_canonical(&expected));
            let actual_expanded = self.expand(&self.declaration_types.resolve_canonical(&actual));
            if crate::types::infer_generic_arguments(
                &expected_expanded,
                &actual_expanded,
                &mut bindings,
            )
            .is_err()
            {
                self.expect(&expected, actual, argument.span(), "argument");
            } else {
                bindings.retain(|name, _| !self.generic_bounds.contains_key(name));
            }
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
        .is_some()
        {
            return;
        }
        if !self.generic_bounds.is_empty() {
            // A blanket impl can equate two projections only under the body's bounds.
            let bounds = self
                .generic_bounds
                .iter()
                .map(|(name, bounds)| {
                    (
                        name.clone(),
                        Type::BoundVariable {
                            name: name.clone(),
                            bounds: bounds.iter().map(|bound| self.syntax_type(bound)).collect(),
                        },
                    )
                })
                .collect();
            let normalize = |ty: &Type| {
                self.declaration_types
                    .resolve_canonical(&ty.substitute(&bounds))
                    .substitute(&variables)
            };
            if merge_types(&normalize(&expected), &normalize(&actual)).is_some() {
                return;
            }
        }
        self.diagnostic(
            format!("{subject} expects `{expected}`, found `{actual}`"),
            span,
        );
    }

    fn expand(&self, ty: &Type) -> Type {
        let resolved = self.declaration_types.resolve_canonical(ty);
        if resolved != *ty {
            return self.expand(&resolved);
        }
        let (name, arguments) = match ty {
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
            Type::ArrayParameter { element, length } => {
                return Type::ArrayParameter {
                    element: Box::new(self.expand(element)),
                    length: length.clone(),
                };
            }
            Type::Slice(element) => {
                return Type::Slice(Box::new(self.expand(element)));
            }
            Type::Reference { mutable, inner } => {
                return Type::Reference {
                    mutable: *mutable,
                    inner: Box::new(self.expand(inner)),
                };
            }
            Type::Named { name, arguments } => (name, arguments),
            Type::ConstrainedTrait {
                name,
                arguments,
                bindings,
            } => {
                return Type::ConstrainedTrait {
                    name: name.clone(),
                    arguments: arguments
                        .iter()
                        .map(|argument| self.expand(argument))
                        .collect(),
                    bindings: bindings
                        .iter()
                        .map(|(item, ty)| (item.clone(), self.expand(ty)))
                        .collect(),
                };
            }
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

    fn has_non_primitive_member(&self, receiver: &Type, name: &str) -> bool {
        let assumptions = self.generic_assumptions();
        let resolved = self
            .declaration_types
            .resolve_canonical(receiver)
            .substitute(&assumptions);
        let (target, _) = self
            .declaration_types
            .resolve_member_target(&resolved, name);
        self.declaration_types.has_inherent_method(&target, name)
            || self.declaration_types.has_field(&target, name)
            || matches!(&target, Type::BoundVariable { bounds, .. }
                if !self.declaration_types.bound_member_candidates(bounds, &target, name).is_empty())
            || crate::standard_library::builtin_member_for_type(&target, name).is_some()
            || self
                .declaration_types
                .member_candidates(&target, name)
                .is_some_and(|candidates| !candidates.is_empty())
            || !crate::standard_library::builtin_trait_default_candidates(name, |owner| {
                self.declaration_types.implements_trait(&target, owner)
            })
            .is_empty()
            || !crate::standard_library::native_trait_method_candidates(name, |owner| {
                self.declaration_types.implements_trait(&target, owner)
            })
            .is_empty()
    }

    fn check_index_expression(
        &mut self,
        expression: &Expr,
        object: &Expr,
        index: &Expr,
        borrowed: bool,
    ) {
        self.expression(object);
        self.expression(index);
        let object_ty = self
            .declaration_types
            .peel_deref_chain(&self.declaration_types.resolve_canonical(&self.ty(object)));
        if let Some(owner) = crate::standard_library::builtin_owner_name(&object_ty)
            && matches!(owner, "HashMap" | "BTreeMap")
            && let Type::Named { arguments, .. } = &object_ty
            && arguments.len() == 2
        {
            let key_ty = self.declaration_types.resolve_canonical(&arguments[0]);
            let expected_key = if key_ty == Type::String {
                Type::str_ref()
            } else {
                Type::Reference {
                    mutable: false,
                    inner: Box::new(key_ty.clone()),
                }
            };
            self.expect(&expected_key, self.ty(index), index.span(), "map index");
            if key_ty != Type::Unknown {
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
                let check_key = key_ty.substitute(&assumptions);
                let required_traits: &[&str] = if owner == "HashMap" {
                    &["core::cmp::Eq", "core::hash::Hash"]
                } else {
                    &["core::cmp::Ord"]
                };
                for required_name in required_traits {
                    let required = Type::named(*required_name);
                    if self
                        .declaration_types
                        .trait_obligation(&check_key, &required)
                        != crate::semantic::TraitObligation::Satisfied
                    {
                        self.diagnostic(
                            format!(
                                "type `{check_key}` does not implement required trait `{required}` for indexing `{owner}`"
                            ),
                            expression.span(),
                        );
                    }
                }
            }
            return;
        }
        let index_ty = self.declaration_types.resolve_canonical(&self.ty(index));
        let is_range = matches!(index, Expr::Range { .. })
            || crate::standard_library::builtin_owner_name(&index_ty) == Some("Range")
            || matches!(self.ty(expression), Type::Slice(_));
        if is_range {
            let expected_range = Type::Named {
                name: "Range".into(),
                arguments: vec![Type::USIZE],
            };
            self.expect(&expected_range, index_ty, index.span(), "slice range");
            if !borrowed {
                let diagnostic = AnalysisDiagnostic::error(
                    "cannot use unsized slice value directly; borrow it with `&` or `&mut`",
                    expression.span(),
                );
                self.generic_type_diagnostics.push(diagnostic.clone());
                self.diagnostics.push(diagnostic);
            }
        } else {
            self.expect(&Type::USIZE, index_ty, index.span(), "collection index");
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
