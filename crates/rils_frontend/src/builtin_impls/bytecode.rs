//! Ordinary generic function bodies for declaration-selected implementation calls.
use std::collections::HashSet;

use crate::ast::{BinaryOp, Expr};

use super::*;

struct CachedBuiltinImpl {
    function_name: String,
    method_name: String,
    is_dynamic_trait: bool,
    referenced_names: HashSet<String>,
    stmt: Stmt,
    source: crate::SourceFile,
}

pub(crate) fn collect_ast_names(statements: &[Stmt], out: &mut HashSet<String>) {
    let mut namespace = Vec::new();
    crate::semantic::visit::visit_statements(
        statements,
        &mut namespace,
        None,
        &mut |expr, _, _| match expr {
            Expr::Member { name, .. } => {
                out.insert(name.clone());
                if matches!(name.as_str(), "zip" | "chain" | "flat_map" | "flatten") {
                    out.insert("into_iter".to_owned());
                }
            }
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                for segment in segments {
                    out.insert(segment.clone());
                }
            }
            Expr::QualifiedPath {
                trait_name, member, ..
            } => {
                out.insert(member.clone());
                for segment in trait_name.split("::") {
                    out.insert(segment.to_owned());
                }
            }
            Expr::Variable { name, .. } => {
                out.insert(name.clone());
            }
            Expr::Try { .. } => {
                out.insert("from".to_owned());
            }
            Expr::Binary { operator, .. } => match operator {
                BinaryOp::NotEqual => {
                    out.insert("ne".to_owned());
                }
                BinaryOp::Less
                | BinaryOp::LessEqual
                | BinaryOp::Greater
                | BinaryOp::GreaterEqual => {
                    out.insert("lt".to_owned());
                    out.insert("le".to_owned());
                    out.insert("gt".to_owned());
                    out.insert("ge".to_owned());
                }
                _ => {}
            },
            _ => {}
        },
    );
    for statement in statements {
        collect_stmt_extras(statement, out);
    }
}

fn collect_stmt_extras(statement: &Stmt, out: &mut HashSet<String>) {
    match statement {
        Stmt::Module {
            statements: Some(children),
            ..
        } => {
            for child in children {
                collect_stmt_extras(child, out);
            }
        }
        Stmt::Trait { methods, .. } => {
            for method in methods {
                if let Some(body) = &method.body {
                    collect_ast_names(&body.statements, out);
                }
            }
        }
        Stmt::Impl { methods, .. } => {
            for method in methods {
                for child in &method.body.statements {
                    collect_stmt_extras(child, out);
                }
            }
        }
        Stmt::Function { body, .. }
        | Stmt::Loop { body, .. }
        | Stmt::While { body, .. }
        | Stmt::WhileLet { body, .. } => {
            for child in &body.statements {
                collect_stmt_extras(child, out);
            }
        }
        Stmt::For { body, .. } => {
            out.insert("into_iter".to_owned());
            out.insert("next".to_owned());
            for child in &body.statements {
                collect_stmt_extras(child, out);
            }
        }
        Stmt::Let {
            else_branch: Some(block),
            ..
        } => {
            for child in &block.statements {
                collect_stmt_extras(child, out);
            }
        }
        Stmt::Use { imports, .. } => {
            for import in imports {
                for segment in &import.path {
                    out.insert(segment.clone());
                }
            }
        }
        _ => {}
    }
}

fn is_dynamic_trait_impl(implementation: &BuiltinImpl) -> bool {
    let Some(trait_type) = &implementation.trait_type else {
        return false;
    };
    let builtin_trait = match trait_type {
        Type::Named { name, .. } | Type::ConstrainedTrait { name, .. } => {
            crate::standard_library::builtin_trait_name(name)
        }
        _ => None,
    };
    !matches!(
        builtin_trait,
        Some(
            "From" | "Into" | "TryFrom" | "TryInto" | "FromIterator" | "Extend" | "Sum" | "FromStr"
        )
    )
}

fn build_bytecode_builtin_impls(
    owner_source: crate::SourceId,
    generated_sources: &mut Vec<crate::SourceFile>,
) -> Vec<CachedBuiltinImpl> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for declaration in rils_builtins::BUILTIN_IMPLS {
        let source = crate::trait_defaults::generated_source_id(
            "stdlib-impl",
            declaration.id,
            owner_source,
            generated_sources,
        );
        let source_file = generated_sources
            .last()
            .expect("generated source pushed")
            .clone();
        let implementation = parse_impl(
            declaration.id,
            declaration.module,
            declaration.source,
            declaration.method_docs,
            source,
        );
        let is_dynamic_trait = is_dynamic_trait_impl(&implementation);
        let bindings = HashMap::from([(String::from("Self"), implementation.target.clone())]);
        for declared_method in &implementation.methods {
            let function_name =
                builtin_impl_function_name(implementation.id, &declared_method.name);
            if !seen.insert(function_name.clone()) {
                continue;
            }
            let method = specialize_method(
                &implementation,
                &implementation.target,
                &declared_method.name,
                &bindings,
            )
            .expect("declared method");
            let mut generic_parameters = implementation.generic_parameters.clone();
            generic_parameters.extend(method.generic_parameters);
            let mut referenced_names = HashSet::new();
            collect_ast_names(&method.body.statements, &mut referenced_names);
            let stmt = Stmt::Function {
                visibility: crate::ast::Visibility::Private,
                attributes: Vec::new(),
                name: function_name.clone(),
                name_span: method.name_span,
                generic_parameters,
                parameters: method.parameters,
                return_type: method.return_type,
                body: method.body,
                span: method.span,
            };
            entries.push(CachedBuiltinImpl {
                function_name,
                method_name: declared_method.name.clone(),
                is_dynamic_trait,
                referenced_names,
                stmt,
                source: source_file.clone(),
            });
        }
    }
    entries
}

fn cached_unknown_builtin_impls() -> &'static [CachedBuiltinImpl] {
    static CACHED: OnceLock<Vec<CachedBuiltinImpl>> = OnceLock::new();
    CACHED.get_or_init(|| {
        // Reserve a disjoint generated-source namespace (0x4100) so cached stdlib impl
        // spans can never collide with `SourceId::UNKNOWN` (0) trait-default expansions.
        let mut sources = Vec::new();
        build_bytecode_builtin_impls(crate::SourceId::new(0x4100), &mut sources)
    })
}

pub(crate) fn transitive_reachable_names(programs: &[&Program]) -> HashSet<String> {
    let mut needed = HashSet::new();
    for program in programs {
        collect_ast_names(&program.statements, &mut needed);
    }
    let impls = cached_unknown_builtin_impls();
    let defaults = crate::trait_defaults::cached_trait_default_deps();
    loop {
        let before = needed.len();
        for entry in impls {
            if entry.is_dynamic_trait || needed.contains(&entry.method_name) {
                needed.extend(entry.referenced_names.iter().cloned());
            }
        }
        for (method_name, refs) in defaults {
            if needed.contains(method_name) {
                needed.extend(refs.iter().cloned());
            }
        }
        if needed.len() == before {
            break;
        }
    }
    needed
}

fn append_filtered(
    program: &mut Program,
    entries: &[CachedBuiltinImpl],
    reachable: Option<&HashSet<String>>,
) {
    let existing: HashSet<String> = program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::Function { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    let mut existing_sources: HashSet<crate::SourceId> = program
        .generated_sources
        .iter()
        .map(|file| file.id)
        .collect();
    for entry in entries {
        if let Some(names) = reachable
            && !entry.is_dynamic_trait
            && !names.contains(&entry.method_name)
        {
            continue;
        }
        if !existing.contains(&entry.function_name) {
            program.statements.push(entry.stmt.clone());
            if existing_sources.insert(entry.source.id) {
                program.generated_sources.push(entry.source.clone());
            }
        }
    }
}

pub fn append_bytecode_builtin_impls(program: &mut Program, owner_source: crate::SourceId) {
    if owner_source == crate::SourceId::UNKNOWN {
        append_filtered(program, cached_unknown_builtin_impls(), None);
        return;
    }
    let mut sources = program.generated_sources.clone();
    let entries = build_bytecode_builtin_impls(owner_source, &mut sources);
    append_filtered(program, &entries, None);
}

/// Appends only the standard-library implementation bodies transitively reachable
/// from `program` (and any sibling `extra_programs`), avoiding full frontend analysis
/// of unused stdlib templates on every compilation.
pub fn append_reachable_bytecode_builtin_impls(
    program: &mut Program,
    extra_programs: &[&Program],
    owner_source: crate::SourceId,
) {
    let mut all_programs = Vec::with_capacity(1 + extra_programs.len());
    all_programs.push(&*program);
    all_programs.extend_from_slice(extra_programs);
    let reachable = transitive_reachable_names(&all_programs);
    if owner_source == crate::SourceId::UNKNOWN {
        append_filtered(program, cached_unknown_builtin_impls(), Some(&reachable));
        return;
    }
    let mut sources = program.generated_sources.clone();
    let entries = build_bytecode_builtin_impls(owner_source, &mut sources);
    append_filtered(program, &entries, Some(&reachable));
}
