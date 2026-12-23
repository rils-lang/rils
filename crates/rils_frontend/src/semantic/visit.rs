use crate::{
    Type,
    ast::{Block, Expr, Stmt},
};

use super::qualified_name;

pub(crate) fn visit_statements(
    statements: &[Stmt],
    namespace: &mut Vec<String>,
    self_type: Option<&str>,
    visitor: &mut impl FnMut(&Expr, &[String], Option<&str>),
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(statements),
                ..
            } => {
                namespace.push(name.clone());
                visit_statements(statements, namespace, self_type, visitor);
                namespace.pop();
            }
            Stmt::Let {
                initializer,
                else_branch,
                ..
            } => {
                visit_expression(initializer, namespace, self_type, visitor);
                if let Some(else_branch) = else_branch {
                    visit_block(else_branch, namespace, self_type, visitor);
                }
            }
            Stmt::Function { body, .. } => visit_block(body, namespace, self_type, visitor),
            Stmt::Impl {
                target, methods, ..
            } => {
                let impl_type = match target {
                    Type::Named { name, .. } => Some(qualified_name(namespace, name)),
                    _ => None,
                };
                for method in methods {
                    let mut scope = method
                        .definition_module
                        .clone()
                        .unwrap_or_else(|| namespace.clone());
                    visit_block(&method.body, &mut scope, impl_type.as_deref(), visitor);
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                visit_expression(condition, namespace, self_type, visitor);
                visit_block(body, namespace, self_type, visitor);
            }
            Stmt::WhileLet { value, body, .. } => {
                visit_expression(value, namespace, self_type, visitor);
                visit_block(body, namespace, self_type, visitor);
            }
            Stmt::Loop { body, .. } => visit_block(body, namespace, self_type, visitor),
            Stmt::For { iterable, body, .. } => {
                visit_expression(iterable, namespace, self_type, visitor);
                visit_block(body, namespace, self_type, visitor);
            }
            Stmt::Return { value, .. } | Stmt::Break { value, .. } => {
                if let Some(value) = value {
                    visit_expression(value, namespace, self_type, visitor);
                }
            }
            Stmt::Expr { expression, .. } => {
                visit_expression(expression, namespace, self_type, visitor)
            }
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
}

fn visit_block(
    block: &Block,
    namespace: &mut Vec<String>,
    self_type: Option<&str>,
    visitor: &mut impl FnMut(&Expr, &[String], Option<&str>),
) {
    visit_statements(&block.statements, namespace, self_type, visitor);
}

fn visit_expression(
    expression: &Expr,
    namespace: &mut Vec<String>,
    self_type: Option<&str>,
    visitor: &mut impl FnMut(&Expr, &[String], Option<&str>),
) {
    visitor(expression, namespace, self_type);
    match expression {
        Expr::Member { object, .. }
        | Expr::Borrow { target: object, .. }
        | Expr::Unary {
            operand: object, ..
        }
        | Expr::Cast {
            operand: object, ..
        }
        | Expr::Try {
            operand: object, ..
        } => visit_expression(object, namespace, self_type, visitor),
        Expr::Index { object, index, .. } => {
            visit_expression(object, namespace, self_type, visitor);
            visit_expression(index, namespace, self_type, visitor);
        }
        Expr::Tuple { elements, .. } | Expr::Array { elements, .. } => {
            for element in elements {
                visit_expression(element, namespace, self_type, visitor);
            }
            if let Expr::Array {
                repeat: Some(repeat),
                ..
            } = expression
            {
                visit_expression(repeat, namespace, self_type, visitor);
            }
        }
        Expr::RecordLiteral { fields, .. } => {
            for field in fields {
                visit_expression(&field.value, namespace, self_type, visitor);
            }
        }
        Expr::Assign { target, value, .. } => {
            visit_expression(target, namespace, self_type, visitor);
            visit_expression(value, namespace, self_type, visitor);
        }
        Expr::Binary { left, right, .. }
        | Expr::Logical { left, right, .. }
        | Expr::Range {
            start: left,
            end: right,
            ..
        } => {
            visit_expression(left, namespace, self_type, visitor);
            visit_expression(right, namespace, self_type, visitor);
        }
        Expr::Call {
            callee, arguments, ..
        } => {
            visit_expression(callee, namespace, self_type, visitor);
            for argument in arguments {
                visit_expression(argument, namespace, self_type, visitor);
            }
        }
        Expr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            visit_expression(condition, namespace, self_type, visitor);
            visit_block(then_branch, namespace, self_type, visitor);
            if let Some(else_branch) = else_branch {
                visit_expression(else_branch, namespace, self_type, visitor);
            }
        }
        Expr::IfLet {
            value,
            then_branch,
            else_branch,
            ..
        } => {
            visit_expression(value, namespace, self_type, visitor);
            visit_block(then_branch, namespace, self_type, visitor);
            if let Some(else_branch) = else_branch {
                visit_expression(else_branch, namespace, self_type, visitor);
            }
        }
        Expr::Match { value, arms, .. } => {
            visit_expression(value, namespace, self_type, visitor);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    visit_expression(guard, namespace, self_type, visitor);
                }
                visit_expression(&arm.expression, namespace, self_type, visitor);
            }
        }
        Expr::Closure { body, .. } => visit_block(body, namespace, self_type, visitor),
        Expr::Block(block) => visit_block(block, namespace, self_type, visitor),
        Expr::Literal { .. }
        | Expr::Variable { .. }
        | Expr::Path { .. }
        | Expr::GenericPath { .. }
        | Expr::QualifiedPath { .. } => {}
    }
}

pub(super) fn visit_pattern_sites(
    statements: &[Stmt],
    namespace: &mut Vec<String>,
    self_type: Option<&str>,
    visitor: &mut impl FnMut(&crate::ast::Pattern, &[String], Option<&str>),
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(statements),
                ..
            } => {
                namespace.push(name.clone());
                visit_pattern_sites(statements, namespace, self_type, visitor);
                namespace.pop();
            }
            Stmt::Let {
                pattern,
                initializer,
                else_branch,
                ..
            } => {
                visitor(pattern, namespace, self_type);
                visit_expr_pattern_sites(initializer, namespace, self_type, visitor);
                if let Some(else_branch) = else_branch {
                    visit_pattern_sites(&else_branch.statements, namespace, self_type, visitor);
                }
            }
            Stmt::Function { body, .. } | Stmt::Loop { body, .. } => {
                visit_pattern_sites(&body.statements, namespace, self_type, visitor);
            }
            Stmt::Impl {
                target, methods, ..
            } => {
                let impl_type = match target {
                    Type::Named { name, .. } => Some(qualified_name(namespace, name)),
                    _ => None,
                };
                for method in methods {
                    let mut scope = method
                        .definition_module
                        .clone()
                        .unwrap_or_else(|| namespace.clone());
                    visit_pattern_sites(
                        &method.body.statements,
                        &mut scope,
                        impl_type.as_deref(),
                        visitor,
                    );
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                visit_expr_pattern_sites(condition, namespace, self_type, visitor);
                visit_pattern_sites(&body.statements, namespace, self_type, visitor);
            }
            Stmt::WhileLet {
                pattern,
                value,
                body,
                ..
            } => {
                visitor(pattern, namespace, self_type);
                visit_expr_pattern_sites(value, namespace, self_type, visitor);
                visit_pattern_sites(&body.statements, namespace, self_type, visitor);
            }
            Stmt::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                visitor(pattern, namespace, self_type);
                visit_expr_pattern_sites(iterable, namespace, self_type, visitor);
                visit_pattern_sites(&body.statements, namespace, self_type, visitor);
            }
            Stmt::Return { value, .. } | Stmt::Break { value, .. } => {
                if let Some(value) = value {
                    visit_expr_pattern_sites(value, namespace, self_type, visitor);
                }
            }
            Stmt::Expr { expression, .. } => {
                visit_expr_pattern_sites(expression, namespace, self_type, visitor);
            }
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
}

fn visit_expr_pattern_sites(
    expression: &Expr,
    namespace: &mut Vec<String>,
    self_type: Option<&str>,
    visitor: &mut impl FnMut(&crate::ast::Pattern, &[String], Option<&str>),
) {
    match expression {
        Expr::Member { object, .. }
        | Expr::Borrow { target: object, .. }
        | Expr::Unary {
            operand: object, ..
        }
        | Expr::Cast {
            operand: object, ..
        }
        | Expr::Try {
            operand: object, ..
        } => visit_expr_pattern_sites(object, namespace, self_type, visitor),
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
            visit_expr_pattern_sites(object, namespace, self_type, visitor);
            visit_expr_pattern_sites(index, namespace, self_type, visitor);
        }
        Expr::Tuple { elements, .. } | Expr::Array { elements, .. } => {
            for element in elements {
                visit_expr_pattern_sites(element, namespace, self_type, visitor);
            }
            if let Expr::Array {
                repeat: Some(repeat),
                ..
            } = expression
            {
                visit_expr_pattern_sites(repeat, namespace, self_type, visitor);
            }
        }
        Expr::RecordLiteral { fields, .. } => {
            for field in fields {
                visit_expr_pattern_sites(&field.value, namespace, self_type, visitor);
            }
        }
        Expr::Call {
            callee, arguments, ..
        } => {
            visit_expr_pattern_sites(callee, namespace, self_type, visitor);
            for argument in arguments {
                visit_expr_pattern_sites(argument, namespace, self_type, visitor);
            }
        }
        Expr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            visit_expr_pattern_sites(condition, namespace, self_type, visitor);
            visit_pattern_sites(&then_branch.statements, namespace, self_type, visitor);
            if let Some(else_branch) = else_branch {
                visit_expr_pattern_sites(else_branch, namespace, self_type, visitor);
            }
        }
        Expr::IfLet {
            pattern,
            value,
            then_branch,
            else_branch,
            ..
        } => {
            visitor(pattern, namespace, self_type);
            visit_expr_pattern_sites(value, namespace, self_type, visitor);
            visit_pattern_sites(&then_branch.statements, namespace, self_type, visitor);
            if let Some(else_branch) = else_branch {
                visit_expr_pattern_sites(else_branch, namespace, self_type, visitor);
            }
        }
        Expr::Match { value, arms, .. } => {
            visit_expr_pattern_sites(value, namespace, self_type, visitor);
            for arm in arms {
                visitor(&arm.pattern, namespace, self_type);
                if let Some(guard) = &arm.guard {
                    visit_expr_pattern_sites(guard, namespace, self_type, visitor);
                }
                visit_expr_pattern_sites(&arm.expression, namespace, self_type, visitor);
            }
        }
        Expr::Closure { body, .. } => {
            visit_pattern_sites(&body.statements, namespace, self_type, visitor)
        }
        Expr::Block(block) => visit_pattern_sites(&block.statements, namespace, self_type, visitor),
        Expr::Literal { .. }
        | Expr::Variable { .. }
        | Expr::Path { .. }
        | Expr::GenericPath { .. }
        | Expr::QualifiedPath { .. } => {}
    }
}
