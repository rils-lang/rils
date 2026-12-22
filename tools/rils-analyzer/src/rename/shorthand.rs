use rils_frontend::{
    SymbolId,
    analysis::DocumentAnalysis,
    ast::{Block, Expr, Pattern, Stmt},
    source::Span,
};

use super::{RawTextEdit, mut_keyword_start};

pub(super) fn collect_shorthand_field_pattern_edits(
    statements: &[Stmt],
    doc_analysis: &DocumentAnalysis,
    owner_type_id: SymbolId,
    old_name: &str,
    new_name: &str,
    text: &str,
    out: &mut Vec<RawTextEdit>,
) {
    visit_ast_in_statements(
        statements,
        &mut |pattern| {
            if let Pattern::Record {
                path,
                fields,
                field_spans,
                span,
                ..
            } = pattern
                && matches_owner_path(path, *span, doc_analysis, owner_type_id)
            {
                for ((field_name, subpattern), field_span) in fields.iter().zip(field_spans) {
                    if field_name == old_name
                        && subpattern.span() == *field_span
                        && text.get(field_span.start..field_span.end) == Some(old_name)
                    {
                        let is_mut = matches!(subpattern, Pattern::Binding { mutable: true, .. });
                        if is_mut && let Some(mut_start) = mut_keyword_start(text, field_span.start)
                        {
                            out.push(RawTextEdit {
                                start: mut_start,
                                end: field_span.end,
                                new_text: format!("{new_name}: mut {old_name}"),
                            });
                        } else {
                            out.push(RawTextEdit {
                                start: field_span.start,
                                end: field_span.end,
                                new_text: format!("{new_name}: {old_name}"),
                            });
                        }
                    }
                }
            }
        },
        &mut |_| {},
    );
}

pub(super) fn collect_shorthand_field_literal_edits(
    statements: &[Stmt],
    doc_analysis: &DocumentAnalysis,
    owner_type_id: SymbolId,
    old_name: &str,
    new_name: &str,
    text: &str,
    out: &mut Vec<RawTextEdit>,
) {
    visit_ast_in_statements(statements, &mut |_| {}, &mut |expr| {
        if let Expr::RecordLiteral { path, fields, span } = expr
            && matches_owner_path(path, *span, doc_analysis, owner_type_id)
        {
            for field in fields {
                if field.name == old_name
                    && field.value.span() == field.name_span
                    && text.get(field.name_span.start..field.name_span.end) == Some(old_name)
                {
                    out.push(RawTextEdit {
                        start: field.name_span.start,
                        end: field.name_span.end,
                        new_text: format!("{new_name}: {old_name}"),
                    });
                }
            }
        }
    });
}

pub(super) fn shorthand_record_pattern_binding_mutability(
    statements: &[Stmt],
    target_span: Span,
) -> Option<bool> {
    let mut found = None;
    visit_ast_in_statements(
        statements,
        &mut |pattern| {
            if let Pattern::Record {
                fields,
                field_spans,
                ..
            } = pattern
            {
                for ((_, subpattern), field_span) in fields.iter().zip(field_spans) {
                    if *field_span == target_span && subpattern.span() == *field_span {
                        found = Some(matches!(subpattern, Pattern::Binding { mutable: true, .. }));
                    }
                }
            }
        },
        &mut |_| {},
    );
    found
}

pub(super) fn is_shorthand_record_literal_span(statements: &[Stmt], target_span: Span) -> bool {
    let mut found = false;
    visit_ast_in_statements(statements, &mut |_| {}, &mut |expr| {
        if let Expr::RecordLiteral { fields, .. } = expr {
            for field in fields {
                if field.name_span == target_span && field.value.span() == field.name_span {
                    found = true;
                }
            }
        }
    });
    found
}

fn matches_owner_path(
    path: &[String],
    span: Span,
    doc_analysis: &DocumentAnalysis,
    owner_type_id: SymbolId,
) -> bool {
    let Some((type_name, prefix)) = path.split_last() else {
        return false;
    };
    let type_start = span.start
        + prefix
            .iter()
            .map(|segment| segment.len() + 2)
            .sum::<usize>();
    let type_span = Span::in_source(span.source, type_start, type_start + type_name.len());
    doc_analysis.symbols.iter().any(|sym| {
        sym.span == type_span
            && (sym.definition_id == Some(owner_type_id) || sym.symbol_id == Some(owner_type_id))
    })
}

fn visit_ast_in_statements(
    statements: &[Stmt],
    on_pattern: &mut impl FnMut(&Pattern),
    on_expr: &mut impl FnMut(&Expr),
) {
    for stmt in statements {
        match stmt {
            Stmt::Function { body, .. } => visit_ast_in_block(body, on_pattern, on_expr),
            Stmt::Impl { methods, .. } => {
                for method in methods {
                    visit_ast_in_block(&method.body, on_pattern, on_expr);
                }
            }
            Stmt::Trait { methods, .. } => {
                for method in methods {
                    if let Some(body) = &method.body {
                        visit_ast_in_block(body, on_pattern, on_expr);
                    }
                }
            }
            Stmt::Module {
                statements: Some(body),
                ..
            } => visit_ast_in_statements(body, on_pattern, on_expr),
            Stmt::Let {
                pattern,
                initializer,
                else_branch,
                ..
            } => {
                visit_pattern(pattern, on_pattern);
                visit_expr(initializer, on_pattern, on_expr);
                if let Some(else_branch) = else_branch {
                    visit_ast_in_block(else_branch, on_pattern, on_expr);
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                visit_expr(condition, on_pattern, on_expr);
                visit_ast_in_block(body, on_pattern, on_expr);
            }
            Stmt::WhileLet {
                pattern,
                value,
                body,
                ..
            } => {
                visit_pattern(pattern, on_pattern);
                visit_expr(value, on_pattern, on_expr);
                visit_ast_in_block(body, on_pattern, on_expr);
            }
            Stmt::Loop { body, .. } => visit_ast_in_block(body, on_pattern, on_expr),
            Stmt::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                visit_pattern(pattern, on_pattern);
                visit_expr(iterable, on_pattern, on_expr);
                visit_ast_in_block(body, on_pattern, on_expr);
            }
            Stmt::Return {
                value: Some(expr), ..
            }
            | Stmt::Break {
                value: Some(expr), ..
            }
            | Stmt::Expr {
                expression: expr, ..
            } => visit_expr(expr, on_pattern, on_expr),
            _ => {}
        }
    }
}

fn visit_ast_in_block(
    block: &Block,
    on_pattern: &mut impl FnMut(&Pattern),
    on_expr: &mut impl FnMut(&Expr),
) {
    visit_ast_in_statements(&block.statements, on_pattern, on_expr);
}

fn visit_pattern(pattern: &Pattern, on_pattern: &mut impl FnMut(&Pattern)) {
    on_pattern(pattern);
    match pattern {
        Pattern::At { pattern, .. } => visit_pattern(pattern, on_pattern),
        Pattern::Or { patterns, .. } => {
            for alt in patterns {
                visit_pattern(alt, on_pattern);
            }
        }
        Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
            for element in elements {
                visit_pattern(element, on_pattern);
            }
        }
        Pattern::TupleVariant { fields, .. } => {
            for field in fields {
                visit_pattern(field, on_pattern);
            }
        }
        Pattern::Record { fields, .. } => {
            for (_, field) in fields {
                visit_pattern(field, on_pattern);
            }
        }
        _ => {}
    }
}

fn visit_expr(expr: &Expr, on_pattern: &mut impl FnMut(&Pattern), on_expr: &mut impl FnMut(&Expr)) {
    on_expr(expr);
    match expr {
        Expr::Closure { body, .. } | Expr::Block(body) => {
            visit_ast_in_block(body, on_pattern, on_expr)
        }
        Expr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            visit_expr(condition, on_pattern, on_expr);
            visit_ast_in_block(then_branch, on_pattern, on_expr);
            if let Some(else_branch) = else_branch {
                visit_expr(else_branch, on_pattern, on_expr);
            }
        }
        Expr::IfLet {
            pattern,
            value,
            then_branch,
            else_branch,
            ..
        } => {
            visit_pattern(pattern, on_pattern);
            visit_expr(value, on_pattern, on_expr);
            visit_ast_in_block(then_branch, on_pattern, on_expr);
            if let Some(else_branch) = else_branch {
                visit_expr(else_branch, on_pattern, on_expr);
            }
        }
        Expr::Match { value, arms, .. } => {
            visit_expr(value, on_pattern, on_expr);
            for arm in arms {
                visit_pattern(&arm.pattern, on_pattern);
                if let Some(guard) = &arm.guard {
                    visit_expr(guard, on_pattern, on_expr);
                }
                visit_expr(&arm.expression, on_pattern, on_expr);
            }
        }
        Expr::Call {
            callee, arguments, ..
        } => {
            visit_expr(callee, on_pattern, on_expr);
            for arg in arguments {
                visit_expr(arg, on_pattern, on_expr);
            }
        }
        Expr::Binary { left, right, .. }
        | Expr::Logical { left, right, .. }
        | Expr::Range {
            start: left,
            end: right,
            ..
        } => {
            visit_expr(left, on_pattern, on_expr);
            visit_expr(right, on_pattern, on_expr);
        }
        Expr::Unary { operand, .. }
        | Expr::Borrow {
            target: operand, ..
        }
        | Expr::Cast { operand, .. }
        | Expr::Try { operand, .. } => visit_expr(operand, on_pattern, on_expr),
        Expr::Assign { target, value, .. } => {
            visit_expr(target, on_pattern, on_expr);
            visit_expr(value, on_pattern, on_expr);
        }
        Expr::Member { object, .. } => visit_expr(object, on_pattern, on_expr),
        Expr::Index { object, index, .. } => {
            visit_expr(object, on_pattern, on_expr);
            visit_expr(index, on_pattern, on_expr);
        }
        Expr::Tuple { elements, .. } => {
            for elem in elements {
                visit_expr(elem, on_pattern, on_expr);
            }
        }
        Expr::Array {
            elements, repeat, ..
        } => {
            for elem in elements {
                visit_expr(elem, on_pattern, on_expr);
            }
            if let Some(repeat) = repeat {
                visit_expr(repeat, on_pattern, on_expr);
            }
        }
        Expr::RecordLiteral { fields, .. } => {
            for field in fields {
                visit_expr(&field.value, on_pattern, on_expr);
            }
        }
        _ => {}
    }
}
