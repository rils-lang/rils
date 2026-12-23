//! Exact free-variable capture analysis for local functions.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::ast::{Block, Expr, Parameter, Pattern, Stmt};

use super::{FunctionId, LocalId, ScopedBinding, local_functions::LocalGenericTemplate};

pub(super) struct FreeVariables<'a> {
    pub(super) locals: Vec<(String, LocalId)>,
    pub(super) references_self: bool,
    pub(super) direct_functions: Vec<(String, FunctionId)>,
    pub(super) templates: Vec<(String, Rc<LocalGenericTemplate<'a>>)>,
}

pub(super) fn collect<'a>(
    self_name: &'a str,
    parameters: &'a [Parameter],
    body: &'a Block,
    outer_scopes: &[HashMap<String, ScopedBinding<'a>>],
    pattern_ids: &rils_frontend::semantic::PatternIdentityMap,
    typeck_results: &rils_frontend::semantic::TypeckResults,
) -> FreeVariables<'a> {
    let initial_bound = parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect();
    let mut collector = Collector {
        self_name,
        outer_scopes,
        pattern_ids,
        typeck_results,
        bound: vec![initial_bound],
        locals: HashMap::new(),
        direct_functions: HashMap::new(),
        templates: HashMap::new(),
        references_self: false,
    };
    collector.block_contents(body);
    let mut locals = collector
        .locals
        .into_iter()
        .map(|(local, name)| (name, local))
        .collect::<Vec<_>>();
    locals.sort_by_key(|(_, local)| *local);
    let mut direct_functions = collector.direct_functions.into_iter().collect::<Vec<_>>();
    direct_functions.sort_by(|(a, _), (b, _)| a.cmp(b));
    let mut templates = collector.templates.into_iter().collect::<Vec<_>>();
    templates.sort_by(|(a, _), (b, _)| a.cmp(b));
    FreeVariables {
        locals,
        references_self: collector.references_self,
        direct_functions,
        templates,
    }
}

struct Collector<'a, 'b> {
    self_name: &'a str,
    outer_scopes: &'b [HashMap<String, ScopedBinding<'a>>],
    pattern_ids: &'b rils_frontend::semantic::PatternIdentityMap,
    typeck_results: &'b rils_frontend::semantic::TypeckResults,
    bound: Vec<HashSet<&'a str>>,
    locals: HashMap<LocalId, String>,
    direct_functions: HashMap<String, FunctionId>,
    templates: HashMap<String, Rc<LocalGenericTemplate<'a>>>,
    references_self: bool,
}

impl<'a> Collector<'a, '_> {
    fn is_bound(&self, name: &str) -> bool {
        self.bound.iter().rev().any(|scope| scope.contains(name))
    }

    fn record_name(&mut self, name: &str) {
        if self.is_bound(name) {
            return;
        }
        if name == self.self_name {
            self.references_self = true;
            return;
        }
        let Some(binding) = self
            .outer_scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
        else {
            return;
        };
        match binding {
            ScopedBinding::Local(local) | ScopedBinding::GuardRef(local) => {
                self.locals.entry(*local).or_insert_with(|| name.to_owned());
            }
            ScopedBinding::DirectFunction(function) => {
                self.direct_functions
                    .entry(name.to_owned())
                    .or_insert(*function);
            }
            ScopedBinding::GenericTemplate(template) => {
                self.templates
                    .entry(name.to_owned())
                    .or_insert_with(|| Rc::clone(template));
                for (capture_name, capture_local) in &template.outer_captures {
                    self.locals
                        .entry(*capture_local)
                        .or_insert_with(|| capture_name.clone());
                }
            }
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

    fn bind_pattern(&self, pattern: &'a Pattern, scope: &mut HashSet<&'a str>) {
        if let Some(id) = self.pattern_ids.get(pattern)
            && let Some(resolved) = self.typeck_results.executable_pattern(id)
        {
            collect_resolved_pattern_bindings(pattern, resolved, scope);
        } else {
            collect_ast_pattern_bindings(pattern, scope);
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
                self.bind_pattern(pattern, &mut names);
                self.bound.last_mut().unwrap().extend(names);
            }
            Stmt::Function {
                name,
                parameters,
                body,
                ..
            } => {
                self.bound.last_mut().unwrap().insert(name.as_str());
                let parameter_names = parameters
                    .iter()
                    .map(|parameter| parameter.name.as_str())
                    .collect();
                self.bound.push(parameter_names);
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
                self.bind_pattern(pattern, &mut scope);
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
                self.bind_pattern(pattern, &mut scope);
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
            Expr::Variable { name, .. } => self.record_name(name),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                if let [name] = segments.as_slice() {
                    self.record_name(name);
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
                self.bind_pattern(pattern, &mut scope);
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
                    self.bind_pattern(&arm.pattern, &mut scope);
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
                let parameter_names = parameters
                    .iter()
                    .map(|parameter| parameter.name.as_str())
                    .collect();
                self.bound.push(parameter_names);
                self.block_contents(body);
                self.bound.pop();
            }
            Expr::Literal { .. } | Expr::QualifiedPath { .. } => {}
        }
    }
}

fn collect_resolved_pattern_bindings<'a>(
    ast: &'a Pattern,
    resolved: &rils_frontend::semantic::ResolvedPattern,
    bindings: &mut HashSet<&'a str>,
) {
    use rils_frontend::semantic::ResolvedPattern;
    match (ast, resolved) {
        (Pattern::Binding { name, .. }, ResolvedPattern::Binding(_)) => {
            bindings.insert(name.as_str());
        }
        (
            Pattern::At { name, pattern, .. },
            ResolvedPattern::At {
                pattern: resolved_inner,
                ..
            },
        ) => {
            bindings.insert(name.as_str());
            collect_resolved_pattern_bindings(pattern, resolved_inner, bindings);
        }
        (Pattern::Or { patterns, .. }, ResolvedPattern::Or(resolved_alts)) => {
            for (alt, resolved_alt) in patterns.iter().zip(resolved_alts) {
                collect_resolved_pattern_bindings(alt, resolved_alt, bindings);
            }
        }
        (
            Pattern::Tuple { elements, .. },
            ResolvedPattern::Tuple {
                prefix,
                suffix,
                has_rest,
            },
        )
        | (
            Pattern::Array { elements, .. },
            ResolvedPattern::Array {
                prefix,
                suffix,
                has_rest,
            },
        ) => {
            let (ast_prefix, ast_suffix, _) = rils_frontend::semantic::split_rest(elements);
            for (element, resolved_element) in ast_prefix.iter().zip(prefix) {
                collect_resolved_pattern_bindings(element, resolved_element, bindings);
            }
            if *has_rest {
                for (element, resolved_element) in ast_suffix.iter().zip(suffix) {
                    collect_resolved_pattern_bindings(element, resolved_element, bindings);
                }
            }
        }
        (
            Pattern::TupleVariant { fields, .. },
            ResolvedPattern::Variant {
                fields: Some(resolved_fields),
                ..
            },
        ) => {
            let (ast_prefix, ast_suffix, has_rest) = rils_frontend::semantic::split_rest(fields);
            for (field, resolved_field) in ast_prefix.iter().zip(resolved_fields) {
                collect_resolved_pattern_bindings(field, resolved_field, bindings);
            }
            if has_rest {
                let start = resolved_fields.len().saturating_sub(ast_suffix.len());
                for (field, resolved_field) in ast_suffix.iter().zip(&resolved_fields[start..]) {
                    collect_resolved_pattern_bindings(field, resolved_field, bindings);
                }
            }
        }
        (
            Pattern::Record { fields, .. },
            ResolvedPattern::Record {
                fields: resolved, ..
            },
        ) => {
            for ((_, field), (_, resolved_field)) in fields.iter().zip(resolved) {
                collect_resolved_pattern_bindings(field, resolved_field, bindings);
            }
        }
        _ => {}
    }
}

fn collect_ast_pattern_bindings<'a>(pattern: &'a Pattern, bindings: &mut HashSet<&'a str>) {
    match pattern {
        Pattern::Binding { name, .. } => {
            bindings.insert(name.as_str());
        }
        Pattern::At { name, pattern, .. } => {
            bindings.insert(name.as_str());
            collect_ast_pattern_bindings(pattern, bindings);
        }
        Pattern::Or { patterns, .. } => {
            for alt in patterns {
                collect_ast_pattern_bindings(alt, bindings);
            }
        }
        Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
            for element in elements {
                collect_ast_pattern_bindings(element, bindings);
            }
        }
        Pattern::TupleVariant { fields, .. } => {
            for field in fields {
                collect_ast_pattern_bindings(field, bindings);
            }
        }
        Pattern::Record { fields, .. } => {
            for (_, field) in fields {
                collect_ast_pattern_bindings(field, bindings);
            }
        }
        Pattern::Wildcard { .. }
        | Pattern::Rest { .. }
        | Pattern::Literal { .. }
        | Pattern::Path { .. } => {}
    }
}
