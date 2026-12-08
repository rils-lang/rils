//! Lightweight syntactic module-dependency extraction for fine-grained `ModuleCache` invalidation.

use std::collections::HashSet;

use crate::{
    Type,
    ast::{Block, Expr, Pattern, Program, Stmt, UseImportKind, Visibility},
};

use super::module_cache::Unit;

#[derive(Clone, Debug, Default)]
pub(super) struct UnitDependencies {
    /// Canonical module prefixes referenced by this unit (from `use`, qualified paths, types, patterns).
    pub(super) referenced_modules: HashSet<String>,
    /// True if this unit uses any glob import (`use path::*;`), making it conservatively sensitive
    /// to export table additions/changes.
    pub(super) has_glob_import: bool,
    /// True if declaration changes in this unit can affect unrelated modules globally (root/prelude,
    /// `impl`, `trait`, macro definitions, or `pub use` re-exports).
    pub(super) has_global_impact: bool,
}

impl UnitDependencies {
    pub(super) fn extract(module_path: &[String], program: &Program) -> Self {
        let mut deps = Self {
            referenced_modules: HashSet::new(),
            has_glob_import: false,
            has_global_impact: module_path.is_empty()
                || program.macros.iter().any(|m| m.name_span.is_some()),
        };
        let mut scope = module_path.to_vec();
        for type_ref in &program.type_references {
            if type_ref.path.len() >= 2 {
                deps.record_path(&scope, &type_ref.path[..type_ref.path.len() - 1]);
            }
        }
        deps.visit_statements(&mut scope, &program.statements);
        deps
    }

    pub(super) fn depends_on_module(&self, target_module: &str) -> bool {
        if self.has_glob_import || target_module.is_empty() {
            return true;
        }
        if self.referenced_modules.contains(target_module) {
            return true;
        }
        // If this unit imported/referenced an ancestor module (e.g. `use crate::foo;` followed by
        // `foo::bar::item`), treat changes in `foo::bar` as affecting this unit.
        let mut end = target_module.len();
        while let Some(pos) = target_module[..end].rfind("::") {
            if self.referenced_modules.contains(&target_module[..pos]) {
                return true;
            }
            end = pos;
        }
        false
    }

    fn record_path(&mut self, scope: &[String], segments: &[String]) {
        if segments.is_empty() {
            return;
        }
        let mut resolved: Vec<&str> = Vec::new();
        let mut iter = segments.iter().map(String::as_str);
        match iter.next() {
            Some("crate") => {}
            Some("self") => resolved.extend(scope.iter().map(String::as_str)),
            Some("super") => {
                if !scope.is_empty() {
                    resolved.extend(scope[..scope.len() - 1].iter().map(String::as_str));
                }
            }
            Some(first) => {
                // Record both root-relative (`first::...`) and scope-relative (`scope::first::...`)
                // so dependency detection is conservative for both relative and package-rooted paths.
                let mut root_buf = String::from(first);
                self.referenced_modules.insert(root_buf.clone());
                for seg in segments.iter().skip(1) {
                    root_buf.push_str("::");
                    root_buf.push_str(seg);
                    self.referenced_modules.insert(root_buf.clone());
                }
                if !scope.is_empty() {
                    let mut rel_buf = scope.join("::");
                    for seg in segments {
                        rel_buf.push_str("::");
                        rel_buf.push_str(seg);
                        self.referenced_modules.insert(rel_buf.clone());
                    }
                }
                return;
            }
            None => return,
        }
        for seg in iter {
            if seg == "super" {
                resolved.pop();
            } else if seg != "self" {
                resolved.push(seg);
            }
        }
        if resolved.is_empty() {
            return;
        }
        let mut buf = String::new();
        for (idx, seg) in resolved.iter().enumerate() {
            if idx > 0 {
                buf.push_str("::");
            }
            buf.push_str(seg);
            self.referenced_modules.insert(buf.clone());
        }
    }

    fn visit_statements(&mut self, scope: &mut Vec<String>, statements: &[Stmt]) {
        for stmt in statements {
            match stmt {
                Stmt::Module {
                    name, statements, ..
                } => {
                    if let Some(statements) = statements {
                        scope.push(name.clone());
                        self.visit_statements(scope, statements);
                        scope.pop();
                    }
                }
                Stmt::Use {
                    visibility,
                    imports,
                    ..
                } => {
                    if !matches!(visibility, Visibility::Private) {
                        self.has_global_impact = true;
                    }
                    for import in imports {
                        if import.kind == UseImportKind::Glob {
                            self.has_glob_import = true;
                            self.record_path(scope, &import.path);
                        } else if import.path.len() >= 2 {
                            self.record_path(scope, &import.path[..import.path.len() - 1]);
                            // Also record full path in case `use crate::foo::bar;` imports module `foo::bar`.
                            self.record_path(scope, &import.path);
                        } else {
                            self.record_path(scope, &import.path);
                        }
                    }
                }
                Stmt::Impl {
                    generic_parameters,
                    trait_arguments,
                    target,
                    associated_types,
                    methods,
                    ..
                } => {
                    self.has_global_impact = true;
                    for gp in generic_parameters {
                        for b in &gp.bounds {
                            self.visit_type(scope, b);
                        }
                    }
                    for ta in trait_arguments {
                        self.visit_type(scope, ta);
                    }
                    self.visit_type(scope, target);
                    for assoc in associated_types {
                        if let Some(val) = &assoc.value {
                            self.visit_type(scope, val);
                        }
                    }
                    for method in methods {
                        for p in &method.parameters {
                            if let Some(ty) = &p.type_annotation {
                                self.visit_type(scope, ty);
                            }
                        }
                        if let Some(ret) = &method.return_type {
                            self.visit_type(scope, ret);
                        }
                        self.visit_block(scope, &method.body);
                    }
                }
                Stmt::Trait {
                    generic_parameters,
                    bounds,
                    methods,
                    ..
                } => {
                    self.has_global_impact = true;
                    for gp in generic_parameters {
                        for b in &gp.bounds {
                            self.visit_type(scope, b);
                        }
                    }
                    for b in bounds {
                        self.visit_type(scope, b);
                    }
                    for m in methods {
                        for p in &m.parameters {
                            if let Some(ty) = &p.type_annotation {
                                self.visit_type(scope, ty);
                            }
                        }
                        if let Some(ret) = &m.return_type {
                            self.visit_type(scope, ret);
                        }
                        if let Some(body) = &m.body {
                            self.visit_block(scope, body);
                        }
                    }
                }
                Stmt::Function {
                    generic_parameters,
                    parameters,
                    return_type,
                    body,
                    ..
                } => {
                    for gp in generic_parameters {
                        for b in &gp.bounds {
                            self.visit_type(scope, b);
                        }
                    }
                    for p in parameters {
                        if let Some(ty) = &p.type_annotation {
                            self.visit_type(scope, ty);
                        }
                    }
                    if let Some(ret) = return_type {
                        self.visit_type(scope, ret);
                    }
                    self.visit_block(scope, body);
                }
                Stmt::Struct {
                    generic_parameters,
                    fields,
                    ..
                } => {
                    for gp in generic_parameters {
                        for b in &gp.bounds {
                            self.visit_type(scope, b);
                        }
                    }
                    for f in fields {
                        self.visit_type(scope, &f.field.type_annotation);
                    }
                }
                Stmt::Enum {
                    generic_parameters,
                    variants,
                    ..
                } => {
                    for gp in generic_parameters {
                        for b in &gp.bounds {
                            self.visit_type(scope, b);
                        }
                    }
                    for v in variants {
                        match v {
                            crate::ast::EnumVariant::Unit { .. } => {}
                            crate::ast::EnumVariant::Tuple { fields, .. } => {
                                for ty in fields {
                                    self.visit_type(scope, ty);
                                }
                            }
                            crate::ast::EnumVariant::Record { fields, .. } => {
                                for f in fields {
                                    self.visit_type(scope, &f.type_annotation);
                                }
                            }
                        }
                    }
                }
                Stmt::TypeAlias { target, .. } => self.visit_type(scope, target),
                Stmt::Let {
                    pattern,
                    type_annotation,
                    initializer,
                    else_branch,
                    ..
                } => {
                    self.visit_pattern(scope, pattern);
                    if let Some(ty) = type_annotation {
                        self.visit_type(scope, ty);
                    }
                    self.visit_expr(scope, initializer);
                    if let Some(else_branch) = else_branch {
                        self.visit_block(scope, else_branch);
                    }
                }
                Stmt::Return { value, .. } | Stmt::Break { value, .. } => {
                    if let Some(expr) = value {
                        self.visit_expr(scope, expr);
                    }
                }
                Stmt::Continue { .. } => {}
                Stmt::While {
                    condition, body, ..
                } => {
                    self.visit_expr(scope, condition);
                    self.visit_block(scope, body);
                }
                Stmt::WhileLet {
                    pattern,
                    value,
                    body,
                    ..
                } => {
                    self.visit_pattern(scope, pattern);
                    self.visit_expr(scope, value);
                    self.visit_block(scope, body);
                }
                Stmt::Loop { body, .. } => self.visit_block(scope, body),
                Stmt::For {
                    pattern,
                    iterable,
                    body,
                    ..
                } => {
                    self.visit_pattern(scope, pattern);
                    self.visit_expr(scope, iterable);
                    self.visit_block(scope, body);
                }
                Stmt::Expr { expression, .. } => self.visit_expr(scope, expression),
            }
        }
    }

    fn visit_block(&mut self, scope: &mut Vec<String>, block: &Block) {
        self.visit_statements(scope, &block.statements);
    }

    fn visit_type(&mut self, scope: &[String], ty: &Type) {
        match ty {
            Type::Named { name, arguments } => {
                if name.contains("::") {
                    let segs: Vec<String> = name.split("::").map(str::to_owned).collect();
                    if segs.len() >= 2 {
                        self.record_path(scope, &segs[..segs.len() - 1]);
                    }
                }
                for arg in arguments {
                    self.visit_type(scope, arg);
                }
            }
            Type::Option(inner) | Type::Slice(inner) | Type::Reference { inner, .. } => {
                self.visit_type(scope, inner);
            }
            Type::Result(a, b) => {
                self.visit_type(scope, a);
                self.visit_type(scope, b);
            }
            Type::Tuple(items) => {
                for item in items {
                    self.visit_type(scope, item);
                }
            }
            Type::Array { element, .. } => self.visit_type(scope, element),
            Type::Function {
                parameters,
                return_type,
            } => {
                if let Some(params) = parameters {
                    for p in params {
                        self.visit_type(scope, p);
                    }
                }
                self.visit_type(scope, return_type);
            }
            Type::Associated {
                base,
                trait_name,
                trait_arguments,
                arguments,
                ..
            } => {
                self.visit_type(scope, base);
                if let Some(tn) = trait_name
                    && tn.contains("::")
                {
                    let segs: Vec<String> = tn.split("::").map(str::to_owned).collect();
                    if segs.len() >= 2 {
                        self.record_path(scope, &segs[..segs.len() - 1]);
                    }
                }
                for a in trait_arguments {
                    self.visit_type(scope, a);
                }
                for a in arguments {
                    self.visit_type(scope, a);
                }
            }
            Type::BoundVariable { bounds, .. } => {
                for b in bounds {
                    self.visit_type(scope, b);
                }
            }
            _ => {}
        }
    }

    fn visit_pattern(&mut self, scope: &[String], pattern: &Pattern) {
        match pattern {
            Pattern::Wildcard { .. }
            | Pattern::Rest { .. }
            | Pattern::Binding { .. }
            | Pattern::Literal { .. } => {}
            Pattern::At { pattern, .. } => self.visit_pattern(scope, pattern),
            Pattern::Or { patterns, .. } => {
                for item in patterns {
                    self.visit_pattern(scope, item);
                }
            }
            Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
                for element in elements {
                    self.visit_pattern(scope, element);
                }
            }
            Pattern::TupleVariant { path, fields, .. } => {
                if path.len() >= 2 {
                    self.record_path(scope, &path[..path.len() - 1]);
                }
                for f in fields {
                    self.visit_pattern(scope, f);
                }
            }
            Pattern::Record { path, fields, .. } => {
                if path.len() >= 2 {
                    self.record_path(scope, &path[..path.len() - 1]);
                }
                for (_, f) in fields {
                    self.visit_pattern(scope, f);
                }
            }
            Pattern::Path { path, .. } => {
                if path.len() >= 2 {
                    self.record_path(scope, &path[..path.len() - 1]);
                }
            }
        }
    }

    fn visit_expr(&mut self, scope: &mut Vec<String>, expr: &Expr) {
        match expr {
            Expr::Literal { .. } | Expr::Variable { .. } => {}
            Expr::Path { segments, .. } => {
                if segments.len() >= 2 {
                    self.record_path(scope, &segments[..segments.len() - 1]);
                }
            }
            Expr::GenericPath {
                segments,
                owner_arguments,
                arguments,
                ..
            } => {
                if segments.len() >= 2 {
                    self.record_path(scope, &segments[..segments.len() - 1]);
                }
                for arg in owner_arguments {
                    self.visit_type(scope, arg);
                }
                for arg in arguments {
                    self.visit_type(scope, arg);
                }
            }
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                ..
            } => {
                self.visit_type(scope, target);
                if trait_name.contains("::") {
                    let segs: Vec<String> = trait_name.split("::").map(str::to_owned).collect();
                    if segs.len() >= 2 {
                        self.record_path(scope, &segs[..segs.len() - 1]);
                    }
                }
                for arg in trait_arguments {
                    self.visit_type(scope, arg);
                }
            }
            Expr::RecordLiteral { path, fields, .. } => {
                if path.len() >= 2 {
                    self.record_path(scope, &path[..path.len() - 1]);
                }
                for f in fields {
                    self.visit_expr(scope, &f.value);
                }
            }
            Expr::Member { object, .. }
            | Expr::Try {
                operand: object, ..
            }
            | Expr::Borrow { target: object, .. }
            | Expr::Unary {
                operand: object, ..
            } => self.visit_expr(scope, object),
            Expr::Cast {
                operand, target, ..
            } => {
                self.visit_expr(scope, operand);
                self.visit_type(scope, target);
            }
            Expr::Index { object, index, .. } => {
                self.visit_expr(scope, object);
                self.visit_expr(scope, index);
            }
            Expr::Tuple { elements, .. } => {
                for e in elements {
                    self.visit_expr(scope, e);
                }
            }
            Expr::Array {
                elements, repeat, ..
            } => {
                for e in elements {
                    self.visit_expr(scope, e);
                }
                if let Some(r) = repeat {
                    self.visit_expr(scope, r);
                }
            }
            Expr::Assign { target, value, .. } => {
                self.visit_expr(scope, target);
                self.visit_expr(scope, value);
            }
            Expr::Binary { left, right, .. }
            | Expr::Logical { left, right, .. }
            | Expr::Range {
                start: left,
                end: right,
                ..
            } => {
                self.visit_expr(scope, left);
                self.visit_expr(scope, right);
            }
            Expr::Call {
                callee, arguments, ..
            } => {
                self.visit_expr(scope, callee);
                for a in arguments {
                    self.visit_expr(scope, a);
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.visit_expr(scope, condition);
                self.visit_block(scope, then_branch);
                if let Some(e) = else_branch {
                    self.visit_expr(scope, e);
                }
            }
            Expr::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
                ..
            } => {
                self.visit_pattern(scope, pattern);
                self.visit_expr(scope, value);
                self.visit_block(scope, then_branch);
                if let Some(e) = else_branch {
                    self.visit_expr(scope, e);
                }
            }
            Expr::Match { value, arms, .. } => {
                self.visit_expr(scope, value);
                for arm in arms {
                    self.visit_pattern(scope, &arm.pattern);
                    if let Some(guard) = &arm.guard {
                        self.visit_expr(scope, guard);
                    }
                    self.visit_expr(scope, &arm.expression);
                }
            }
            Expr::Block(block) => self.visit_block(scope, block),
        }
    }
}

/// Computes the exact set of unit indices that must be invalidated given `changed_decl_indices`.
pub(super) fn compute_affected_units(
    units: &[Unit],
    old_units: &[Unit],
    unit_deps: &[UnitDependencies],
    changed_decl_indices: &[usize],
) -> HashSet<usize> {
    if changed_decl_indices.is_empty() {
        return HashSet::new();
    }
    // Check whether any declaration-changed unit has global-impact declarations (prelude, impl,
    // trait, macro definition, or pub use re-export) in either its old or new version.
    for &idx in changed_decl_indices {
        if unit_deps[idx].has_global_impact
            || UnitDependencies::extract(&old_units[idx].1, &old_units[idx].2).has_global_impact
        {
            return (0..units.len()).collect();
        }
    }

    let unit_paths: Vec<String> = units.iter().map(|(_, path, _)| path.join("::")).collect();
    let mut affected: HashSet<usize> = changed_decl_indices.iter().copied().collect();
    let mut queue: Vec<usize> = changed_decl_indices.to_vec();

    while let Some(changed_idx) = queue.pop() {
        let changed_path = &unit_paths[changed_idx];
        for (u, deps) in unit_deps.iter().enumerate() {
            if affected.contains(&u) {
                continue;
            }
            if deps.depends_on_module(changed_path) {
                if deps.has_global_impact {
                    // An affected module has `pub use` / `impl` / `trait` -> conservatively
                    // propagate globally.
                    return (0..units.len()).collect();
                }
                affected.insert(u);
                queue.push(u);
            }
        }
    }

    affected
}
