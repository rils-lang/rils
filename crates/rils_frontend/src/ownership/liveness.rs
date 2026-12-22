//! Backward AST liveness analysis for NLL-style last-use borrow release.

use std::collections::{HashMap, HashSet};

use crate::{
    ExprId,
    ast::{Block, Expr, Pattern, Program, Stmt, UnaryOp},
    semantic::ExpressionTypes,
    source::Span,
};

pub(super) type BindingKey = (Span, String);

#[derive(Default)]
pub(super) struct LivenessMap {
    /// Local binding declaration `(Span, name)` keys live when evaluating `ExprId`.
    pub(super) live_at_expr: HashMap<ExprId, HashSet<BindingKey>>,
    /// Local binding declaration `(Span, name)` keys live immediately after `Stmt` completes.
    pub(super) live_after_stmt: HashMap<Span, HashSet<BindingKey>>,
    /// Statement `Span`s shared by more than one statement (e.g. derived/macro bodies).
    pub(super) duplicate_stmt_spans: HashSet<Span>,
    /// Outer bindings referenced inside nested function/closure bodies (keyed by `body.span`).
    pub(super) nested_captures: HashMap<Span, HashSet<BindingKey>>,
}

impl LivenessMap {
    pub(super) fn compute(program: &Program, expression_types: ExpressionTypes<'_>) -> Self {
        let mut resolver = BindingResolver::new(expression_types);
        resolver.resolve_statements(&program.statements);

        let mut result = Self {
            duplicate_stmt_spans: resolver.duplicate_stmt_spans,
            ..Self::default()
        };
        {
            let mut analyzer = BackwardAnalyzer {
                expression_types,
                var_defs: &resolver.var_defs,
                nested_captures: &resolver.nested_captures,
                result: &mut result,
            };
            let mut live = HashSet::new();
            analyzer.walk_statements(&program.statements, &mut live, None);
        }
        result.nested_captures = resolver.nested_captures;
        result
    }
}

/// Forward pass mapping each `Expr::Variable` (`ExprId`) to the declaration `(Span, name)` of the
/// lexical local binding it resolves to, immune to later variable shadowing.
struct BindingResolver<'a> {
    expression_types: ExpressionTypes<'a>,
    scopes: Vec<HashMap<String, BindingKey>>,
    var_defs: HashMap<ExprId, BindingKey>,
    /// Outer bindings referenced inside nested function/closure bodies (keyed by `body.span`).
    nested_captures: HashMap<Span, HashSet<BindingKey>>,
    function_depths: Vec<(usize, Span)>,
    seen_stmt_spans: HashSet<Span>,
    duplicate_stmt_spans: HashSet<Span>,
}

impl<'a> BindingResolver<'a> {
    fn new(expression_types: ExpressionTypes<'a>) -> Self {
        Self {
            expression_types,
            scopes: vec![HashMap::new()],
            var_defs: HashMap::new(),
            nested_captures: HashMap::new(),
            function_depths: Vec::new(),
            seen_stmt_spans: HashSet::new(),
            duplicate_stmt_spans: HashSet::new(),
        }
    }

    fn lookup(&self, name: &str) -> Option<(usize, BindingKey)> {
        self.scopes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(depth, scope)| scope.get(name).cloned().map(|key| (depth, key)))
    }

    fn define(&mut self, name: &str, span: Span) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), (span, name.to_owned()));
        }
    }

    fn resolve_statements(&mut self, statements: &[Stmt]) {
        for statement in statements {
            self.resolve_statement(statement);
        }
    }

    fn resolve_block(&mut self, block: &Block) {
        self.scopes.push(HashMap::new());
        self.resolve_statements(&block.statements);
        self.scopes.pop();
    }

    fn resolve_statement(&mut self, statement: &Stmt) {
        let stmt_span = statement.span();
        if !self.seen_stmt_spans.insert(stmt_span) {
            self.duplicate_stmt_spans.insert(stmt_span);
        }
        match statement {
            Stmt::Module {
                statements: Some(statements),
                ..
            } => {
                self.scopes.push(HashMap::new());
                self.resolve_statements(statements);
                self.scopes.pop();
            }
            Stmt::Let {
                kind,
                pattern,
                initializer,
                else_branch,
                ..
            } => {
                if *kind != crate::ast::BindingKind::Local {
                    return;
                }
                self.resolve_expr(initializer);
                if let Some(else_branch) = else_branch {
                    self.resolve_block(else_branch);
                }
                let pattern = self.expression_types.pattern(pattern);
                self.resolve_pattern(pattern);
            }
            Stmt::Function {
                name,
                name_span,
                parameters,
                body,
                ..
            } => {
                self.define(name, *name_span);
                self.resolve_function(parameters, body);
            }
            Stmt::Impl { methods, .. } => {
                for method in methods {
                    self.resolve_function(&method.parameters, &method.body);
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                self.resolve_expr(condition);
                self.resolve_block(body);
            }
            Stmt::WhileLet {
                pattern,
                value,
                body,
                ..
            } => {
                self.resolve_expr(value);
                self.scopes.push(HashMap::new());
                let pattern = self.expression_types.pattern(pattern);
                self.resolve_pattern(pattern);
                self.resolve_statements(&body.statements);
                self.scopes.pop();
            }
            Stmt::Loop { body, .. } => self.resolve_block(body),
            Stmt::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                self.resolve_expr(iterable);
                self.scopes.push(HashMap::new());
                let pattern = self.expression_types.pattern(pattern);
                self.resolve_pattern(pattern);
                self.resolve_statements(&body.statements);
                self.scopes.pop();
            }
            Stmt::Return { value, .. } | Stmt::Break { value, .. } => {
                if let Some(value) = value {
                    self.resolve_expr(value);
                }
            }
            Stmt::Expr { expression, .. } => self.resolve_expr(expression),
            Stmt::Module {
                statements: None, ..
            }
            | Stmt::Use { .. }
            | Stmt::Struct { .. }
            | Stmt::Enum { .. }
            | Stmt::Trait { .. }
            | Stmt::TypeAlias { .. }
            | Stmt::Continue { .. } => {}
        }
    }

    fn resolve_function(&mut self, parameters: &[crate::ast::Parameter], body: &Block) {
        let base_depth = self.scopes.len();
        self.function_depths.push((base_depth, body.span));
        self.scopes.push(HashMap::new());
        for parameter in parameters {
            self.define(&parameter.name, parameter.span);
        }
        let before = self.var_defs.len();
        self.resolve_statements(&body.statements);
        let _ = before;
        self.scopes.pop();
        self.function_depths.pop();
    }

    fn resolve_pattern(&mut self, pattern: &Pattern) {
        match pattern {
            Pattern::Binding { name, span, .. } => self.define(name, *span),
            Pattern::At {
                name,
                name_span,
                pattern,
                ..
            } => {
                self.define(name, *name_span);
                self.resolve_pattern(pattern);
            }
            Pattern::Or { patterns, .. } => {
                if let Some(first) = patterns.first() {
                    self.resolve_pattern(first);
                }
            }
            Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
                for element in elements {
                    self.resolve_pattern(element);
                }
            }
            Pattern::TupleVariant { fields, .. } => {
                for field in fields {
                    self.resolve_pattern(field);
                }
            }
            Pattern::Record { fields, .. } => {
                for (_, field) in fields {
                    self.resolve_pattern(field);
                }
            }
            Pattern::Wildcard { .. }
            | Pattern::Rest { .. }
            | Pattern::Literal { .. }
            | Pattern::Path { .. } => {}
        }
    }

    fn resolve_expr(&mut self, expression: &Expr) {
        match expression {
            Expr::Variable { name, .. } => {
                if let Some((depth, def_key)) = self.lookup(name)
                    && let Some(id) = self.expression_types.id(expression)
                {
                    self.var_defs.insert(id, def_key.clone());
                    for &(fn_depth, fn_span) in self.function_depths.iter().rev() {
                        if depth < fn_depth {
                            self.nested_captures
                                .entry(fn_span)
                                .or_default()
                                .insert(def_key.clone());
                        } else {
                            break;
                        }
                    }
                }
            }
            Expr::Member { object, .. }
            | Expr::Unary {
                operand: object, ..
            }
            | Expr::Cast {
                operand: object, ..
            }
            | Expr::Borrow { target: object, .. }
            | Expr::Try {
                operand: object, ..
            } => self.resolve_expr(object),
            Expr::Index { object, index, .. } => {
                self.resolve_expr(object);
                self.resolve_expr(index);
            }
            Expr::Binary { left, right, .. }
            | Expr::Logical { left, right, .. }
            | Expr::Range {
                start: left,
                end: right,
                ..
            } => {
                self.resolve_expr(left);
                self.resolve_expr(right);
            }
            Expr::Assign { target, value, .. } => {
                self.resolve_expr(value);
                self.resolve_expr(target);
            }
            Expr::Tuple { elements, .. } => {
                for element in elements {
                    self.resolve_expr(element);
                }
            }
            Expr::Array {
                elements, repeat, ..
            } => {
                for element in elements {
                    self.resolve_expr(element);
                }
                if let Some(repeat) = repeat {
                    self.resolve_expr(repeat);
                }
            }
            Expr::RecordLiteral { fields, .. } => {
                for field in fields {
                    self.resolve_expr(&field.value);
                }
            }
            Expr::Call {
                callee, arguments, ..
            } => {
                self.resolve_expr(callee);
                for argument in arguments {
                    self.resolve_expr(argument);
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.resolve_expr(condition);
                self.resolve_block(then_branch);
                if let Some(branch) = else_branch {
                    self.resolve_expr(branch);
                }
            }
            Expr::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
                ..
            } => {
                self.resolve_expr(value);
                self.scopes.push(HashMap::new());
                let pattern = self.expression_types.pattern(pattern);
                self.resolve_pattern(pattern);
                self.resolve_block(then_branch);
                self.scopes.pop();
                if let Some(branch) = else_branch {
                    self.resolve_expr(branch);
                }
            }
            Expr::Match { value, arms, .. } => {
                self.resolve_expr(value);
                for arm in arms {
                    self.scopes.push(HashMap::new());
                    let pattern = self.expression_types.arm_pattern(arm);
                    self.resolve_pattern(pattern);
                    if let Some(guard) = &arm.guard {
                        self.resolve_expr(guard);
                    }
                    self.resolve_expr(&arm.expression);
                    self.scopes.pop();
                }
            }
            Expr::Closure {
                parameters, body, ..
            } => self.resolve_function(parameters, body),
            Expr::Block(block) => self.resolve_block(block),
            Expr::Literal { .. }
            | Expr::Path { .. }
            | Expr::GenericPath { .. }
            | Expr::QualifiedPath { .. } => {}
        }
    }
}

#[derive(Clone, Copy)]
struct LoopContext<'a> {
    break_live: &'a HashSet<BindingKey>,
    continue_live: &'a HashSet<BindingKey>,
}

struct BackwardAnalyzer<'a> {
    expression_types: ExpressionTypes<'a>,
    var_defs: &'a HashMap<ExprId, BindingKey>,
    nested_captures: &'a HashMap<Span, HashSet<BindingKey>>,
    result: &'a mut LivenessMap,
}

impl<'a> BackwardAnalyzer<'a> {
    fn walk_statements(
        &mut self,
        statements: &[Stmt],
        live: &mut HashSet<BindingKey>,
        loop_ctx: Option<LoopContext<'_>>,
    ) {
        for statement in statements.iter().rev() {
            let stmt_span = statement.span();
            self.result
                .live_after_stmt
                .entry(stmt_span)
                .and_modify(|existing| existing.extend(live.iter().cloned()))
                .or_insert_with(|| live.clone());
            self.walk_statement(statement, live, loop_ctx);
        }
    }

    fn walk_block(
        &mut self,
        block: &Block,
        live: &mut HashSet<BindingKey>,
        loop_ctx: Option<LoopContext<'_>>,
    ) {
        self.walk_statements(&block.statements, live, loop_ctx);
    }

    fn walk_statement(
        &mut self,
        statement: &Stmt,
        live: &mut HashSet<BindingKey>,
        loop_ctx: Option<LoopContext<'_>>,
    ) {
        match statement {
            Stmt::Module {
                statements: Some(statements),
                ..
            } => {
                let mut module_live = HashSet::new();
                self.walk_statements(statements, &mut module_live, None);
            }
            Stmt::Let {
                kind,
                pattern,
                initializer,
                else_branch,
                ..
            } => {
                if *kind != crate::ast::BindingKind::Local {
                    return;
                }
                let pattern = self.expression_types.pattern(pattern);
                Self::remove_pattern_bindings(pattern, live);
                if let Some(else_branch) = else_branch {
                    let mut else_live = HashSet::new();
                    self.walk_block(else_branch, &mut else_live, loop_ctx);
                    live.extend(else_live);
                }
                self.walk_expr(initializer, live, loop_ctx);
            }
            Stmt::Function {
                name,
                name_span,
                body,
                ..
            } => {
                live.remove(&(*name_span, name.clone()));
                if let Some(captured) = self.nested_captures.get(&body.span) {
                    live.extend(captured.iter().cloned());
                }
                let mut fn_live = HashSet::new();
                self.walk_block(body, &mut fn_live, None);
            }
            Stmt::Impl { methods, .. } => {
                for method in methods {
                    let mut fn_live = HashSet::new();
                    self.walk_block(&method.body, &mut fn_live, None);
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                let after = live.clone();
                let mut head = after.clone();
                // Fixed-point iteration over loop back-edge.
                loop {
                    let mut body_live = head.clone();
                    let ctx = LoopContext {
                        break_live: &after,
                        continue_live: &head,
                    };
                    self.walk_block(body, &mut body_live, Some(ctx));
                    let mut next_head = after.clone();
                    next_head.extend(body_live);
                    self.walk_expr(condition, &mut next_head, Some(ctx));
                    if next_head == head {
                        *live = head;
                        break;
                    }
                    head = next_head;
                }
            }
            Stmt::WhileLet {
                pattern,
                value,
                body,
                ..
            } => {
                let after = live.clone();
                let mut head = after.clone();
                let pattern = self.expression_types.pattern(pattern);
                loop {
                    let mut body_live = head.clone();
                    let ctx = LoopContext {
                        break_live: &after,
                        continue_live: &head,
                    };
                    self.walk_block(body, &mut body_live, Some(ctx));
                    Self::remove_pattern_bindings(pattern, &mut body_live);
                    let mut next_head = after.clone();
                    next_head.extend(body_live);
                    self.walk_expr(value, &mut next_head, Some(ctx));
                    if next_head == head {
                        *live = head;
                        break;
                    }
                    head = next_head;
                }
            }
            Stmt::Loop { body, .. } => {
                let after = live.clone();
                let mut head = HashSet::new();
                loop {
                    let mut next_head = head.clone();
                    let ctx = LoopContext {
                        break_live: &after,
                        continue_live: &head,
                    };
                    self.walk_block(body, &mut next_head, Some(ctx));
                    if next_head == head {
                        *live = head;
                        break;
                    }
                    head = next_head;
                }
            }
            Stmt::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                let after = live.clone();
                let mut head = after.clone();
                let pattern = self.expression_types.pattern(pattern);
                loop {
                    let mut body_live = head.clone();
                    let ctx = LoopContext {
                        break_live: &after,
                        continue_live: &head,
                    };
                    self.walk_block(body, &mut body_live, Some(ctx));
                    Self::remove_pattern_bindings(pattern, &mut body_live);
                    let mut next_head = after.clone();
                    next_head.extend(body_live);
                    if next_head == head {
                        *live = head;
                        break;
                    }
                    head = next_head;
                }
                self.walk_expr(iterable, live, loop_ctx);
            }
            Stmt::Return { value, .. } => {
                live.clear();
                if let Some(value) = value {
                    self.walk_expr(value, live, None);
                }
            }
            Stmt::Break { value, .. } => {
                live.clear();
                if let Some(ctx) = loop_ctx {
                    live.extend(ctx.break_live.iter().cloned());
                }
                if let Some(value) = value {
                    self.walk_expr(value, live, loop_ctx);
                }
            }
            Stmt::Continue { .. } => {
                live.clear();
                if let Some(ctx) = loop_ctx {
                    live.extend(ctx.continue_live.iter().cloned());
                }
            }
            Stmt::Expr { expression, .. } => self.walk_expr(expression, live, loop_ctx),
            Stmt::Module {
                statements: None, ..
            }
            | Stmt::Use { .. }
            | Stmt::Struct { .. }
            | Stmt::Enum { .. }
            | Stmt::Trait { .. }
            | Stmt::TypeAlias { .. } => {}
        }
    }

    fn record_expr(&mut self, expression: &Expr, live: &HashSet<BindingKey>) {
        if let Some(id) = self.expression_types.id(expression) {
            self.result
                .live_at_expr
                .entry(id)
                .and_modify(|existing| existing.extend(live.iter().cloned()))
                .or_insert_with(|| live.clone());
        }
    }

    fn remove_pattern_bindings(pattern: &Pattern, live: &mut HashSet<BindingKey>) {
        match pattern {
            Pattern::Binding { name, span, .. } => {
                live.remove(&(*span, name.clone()));
            }
            Pattern::At {
                name,
                name_span,
                pattern,
                ..
            } => {
                live.remove(&(*name_span, name.clone()));
                Self::remove_pattern_bindings(pattern, live);
            }
            Pattern::Or { patterns, .. } => {
                for alt in patterns {
                    Self::remove_pattern_bindings(alt, live);
                }
            }
            Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
                for element in elements {
                    Self::remove_pattern_bindings(element, live);
                }
            }
            Pattern::TupleVariant { fields, .. } => {
                for field in fields {
                    Self::remove_pattern_bindings(field, live);
                }
            }
            Pattern::Record { fields, .. } => {
                for (_, field) in fields {
                    Self::remove_pattern_bindings(field, live);
                }
            }
            Pattern::Wildcard { .. }
            | Pattern::Rest { .. }
            | Pattern::Literal { .. }
            | Pattern::Path { .. } => {}
        }
    }

    fn walk_expr(
        &mut self,
        expression: &Expr,
        live: &mut HashSet<BindingKey>,
        loop_ctx: Option<LoopContext<'_>>,
    ) {
        self.record_expr(expression, live);
        match expression {
            Expr::Variable { .. } => {
                if let Some(id) = self.expression_types.id(expression)
                    && let Some(def_key) = self.var_defs.get(&id)
                {
                    live.insert(def_key.clone());
                }
            }
            Expr::Assign { target, value, .. } => {
                // Evaluation order in Rils: `value` runs first, then `target` is assigned.
                // Walking backward: handle `target` first, then `value`.
                match target.as_ref() {
                    Expr::Variable { .. } => {
                        // Full overwrite of a plain variable kills its prior value before `value`.
                        self.record_expr(target, live);
                        if let Some(id) = self.expression_types.id(target)
                            && let Some(def_key) = self.var_defs.get(&id)
                        {
                            live.remove(def_key);
                        }
                    }
                    Expr::Unary {
                        operator: UnaryOp::Dereference,
                        ..
                    }
                    | Expr::Member { .. }
                    | Expr::Index { .. } => {
                        // Projected or dereferenced assignment reads the base/reference/indices.
                        self.walk_expr(target, live, loop_ctx);
                    }
                    _ => self.walk_expr(target, live, loop_ctx),
                }
                self.walk_expr(value, live, loop_ctx);
            }
            Expr::Member { object, .. }
            | Expr::Unary {
                operand: object, ..
            }
            | Expr::Cast {
                operand: object, ..
            }
            | Expr::Borrow { target: object, .. }
            | Expr::Try {
                operand: object, ..
            } => self.walk_expr(object, live, loop_ctx),
            Expr::Index { object, index, .. } => {
                self.walk_expr(index, live, loop_ctx);
                self.walk_expr(object, live, loop_ctx);
            }
            Expr::Binary { left, right, .. }
            | Expr::Logical { left, right, .. }
            | Expr::Range {
                start: left,
                end: right,
                ..
            } => {
                self.walk_expr(right, live, loop_ctx);
                self.walk_expr(left, live, loop_ctx);
            }
            Expr::Tuple { elements, .. } => {
                for element in elements.iter().rev() {
                    self.walk_expr(element, live, loop_ctx);
                }
            }
            Expr::Array {
                elements, repeat, ..
            } => {
                if let Some(repeat) = repeat {
                    self.walk_expr(repeat, live, loop_ctx);
                }
                for element in elements.iter().rev() {
                    self.walk_expr(element, live, loop_ctx);
                }
            }
            Expr::RecordLiteral { fields, .. } => {
                for field in fields.iter().rev() {
                    self.walk_expr(&field.value, live, loop_ctx);
                }
            }
            Expr::Call {
                callee, arguments, ..
            } => {
                for argument in arguments.iter().rev() {
                    self.walk_expr(argument, live, loop_ctx);
                }
                self.walk_expr(callee, live, loop_ctx);
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                let mut then_live = live.clone();
                self.walk_block(then_branch, &mut then_live, loop_ctx);
                let mut else_live = live.clone();
                if let Some(branch) = else_branch {
                    self.walk_expr(branch, &mut else_live, loop_ctx);
                }
                live.clear();
                live.extend(then_live);
                live.extend(else_live);
                self.walk_expr(condition, live, loop_ctx);
            }
            Expr::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
                ..
            } => {
                let mut then_live = live.clone();
                self.walk_block(then_branch, &mut then_live, loop_ctx);
                let pattern = self.expression_types.pattern(pattern);
                Self::remove_pattern_bindings(pattern, &mut then_live);
                let mut else_live = live.clone();
                if let Some(branch) = else_branch {
                    self.walk_expr(branch, &mut else_live, loop_ctx);
                }
                live.clear();
                live.extend(then_live);
                live.extend(else_live);
                self.walk_expr(value, live, loop_ctx);
            }
            Expr::Match { value, arms, .. } => {
                if !arms.is_empty() {
                    let mut later_live = HashSet::new();
                    for arm in arms.iter().rev() {
                        let mut arm_live = live.clone();
                        self.walk_expr(&arm.expression, &mut arm_live, loop_ctx);
                        let pattern = self.expression_types.arm_pattern(arm);
                        if let Some(guard) = &arm.guard {
                            arm_live.extend(later_live.iter().cloned());
                            self.walk_expr(guard, &mut arm_live, loop_ctx);
                        }
                        Self::remove_pattern_bindings(pattern, &mut arm_live);
                        later_live.extend(arm_live);
                    }
                    *live = later_live;
                }
                self.walk_expr(value, live, loop_ctx);
            }
            Expr::Closure { body, .. } => {
                if let Some(captured) = self.nested_captures.get(&body.span) {
                    live.extend(captured.iter().cloned());
                }
                let mut fn_live = HashSet::new();
                self.walk_block(body, &mut fn_live, None);
            }
            Expr::Block(block) => self.walk_block(block, live, loop_ctx),
            Expr::Literal { .. }
            | Expr::Path { .. }
            | Expr::GenericPath { .. }
            | Expr::QualifiedPath { .. } => {}
        }
    }
}
