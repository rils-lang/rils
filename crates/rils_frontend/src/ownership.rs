use std::collections::{HashMap, HashSet};

mod deferred_permissions;
mod expressions;
mod liveness;
mod loans;
mod module_data;
mod receivers;
mod reference_permissions;
pub(crate) use deferred_permissions::PendingOwner;
pub use deferred_permissions::{
    SharedAccess, SharedProjectionConstraint, SharedProjectionStep, check_shared_projection,
};
pub(crate) use reference_permissions::{
    carries_mutable_reference, clone_carries_mutable_reference,
};
mod regions;
mod scopes;
use liveness::LivenessMap;
use loans::{
    AccessKind, Loan, LoanId, PlaceElem, PlacePath, build_place_path, conflict_message,
    extend_unique_loans, is_early_droppable_ref_type, loan_conflicts_with, may_carry_borrow,
};
use regions::{RegionId, Regions};
use rils_builtins::ReceiverMode;

use crate::{
    analysis::AnalysisDiagnostic,
    ast::{BinaryOp, Block, EnumVariant, Expr, Pattern, Program, Stmt, UnaryOp},
    semantic::ExpressionTypes,
    source::Span,
    types::Type,
};

#[derive(Default)]
pub(crate) struct OwnershipAnalysis {
    pub diagnostics: Vec<AnalysisDiagnostic>,
    pub generic_diagnostics: Vec<AnalysisDiagnostic>,
    pub deferred_projections: Vec<deferred_permissions::PendingProjection>,
    pub early_drops: HashMap<Span, Vec<Span>>,
}

pub(crate) fn analyze(
    program: &Program,
    binding_types: &HashMap<Span, Type>,
    expression_types: ExpressionTypes<'_>,
    declarations: (&crate::semantic::DeclarationTypeResolver, &[String]),
) -> OwnershipAnalysis {
    Checker::new(program, binding_types, expression_types, declarations).run(program)
}

#[derive(Clone)]
struct Binding {
    span: Span,
    module_data: bool,
    constructor: bool,
    mutable: bool,
    guard_read_only: bool,
    ty: Type,
    moved: bool,
    moved_places: HashSet<String>,
    reference_region: Option<RegionId>,
    loans: Vec<LoanId>,
    early_dropped: bool,
}

#[derive(Clone)]
struct Scope {
    region: RegionId,
    bindings: HashMap<String, Binding>,
    shadowed: Vec<(String, Binding)>,
    captured_by_function: bool,
}

impl Scope {
    fn all_bindings(&self) -> impl Iterator<Item = (&str, &Binding)> {
        self.bindings
            .iter()
            .map(|(name, binding)| (name.as_str(), binding))
            .chain(
                self.shadowed
                    .iter()
                    .map(|(name, binding)| (name.as_str(), binding)),
            )
    }

    fn all_bindings_mut(&mut self) -> impl Iterator<Item = (&str, &mut Binding)> {
        self.bindings
            .iter_mut()
            .map(|(name, binding)| (name.as_str(), binding))
            .chain(
                self.shadowed
                    .iter_mut()
                    .map(|(name, binding)| (name.as_str(), binding)),
            )
    }
}

#[derive(Default)]
struct ExpressionValue {
    reference_region: Option<RegionId>,
    loans: Vec<LoanId>,
}

impl ExpressionValue {
    fn contains_reference(&self) -> bool {
        self.reference_region.is_some()
    }
}

type Snapshot = (Vec<Scope>, Vec<LoanId>);

struct Checker<'a> {
    binding_types: &'a HashMap<Span, Type>,
    expression_types: ExpressionTypes<'a>,
    declaration_types: &'a crate::semantic::DeclarationTypeResolver,
    module_path: Vec<String>,
    scopes: Vec<Scope>,
    regions: Regions,
    liveness: LivenessMap,
    loans: Vec<Loan>,
    in_flight_loans: Vec<LoanId>,
    break_states: Vec<Vec<Snapshot>>,
    diagnostics: Vec<AnalysisDiagnostic>,
    generic_diagnostics: Vec<AnalysisDiagnostic>,
    early_drops: HashMap<Span, Vec<Span>>,
    return_destinations: Vec<RegionId>,
    generic_assumptions: HashMap<String, Type>,
    deferred_owner: Option<deferred_permissions::PendingOwner>,
    deferred_projections: Vec<deferred_permissions::PendingProjection>,
}

impl<'a> Checker<'a> {
    fn new(
        program: &Program,
        binding_types: &'a HashMap<Span, Type>,
        expression_types: ExpressionTypes<'a>,
        declarations: (&'a crate::semantic::DeclarationTypeResolver, &'a [String]),
    ) -> Self {
        let liveness = LivenessMap::compute(program, expression_types);
        Self {
            binding_types,
            expression_types,
            declaration_types: declarations.0,
            module_path: declarations.1.to_vec(),
            scopes: vec![Scope {
                region: Regions::ROOT,
                bindings: HashMap::new(),
                shadowed: Vec::new(),
                captured_by_function: false,
            }],
            regions: Regions::new(),
            liveness,
            loans: Vec::new(),
            in_flight_loans: Vec::new(),
            break_states: Vec::new(),
            diagnostics: Vec::new(),
            generic_diagnostics: Vec::new(),
            early_drops: HashMap::new(),
            return_destinations: Vec::new(),
            generic_assumptions: HashMap::new(),
            deferred_owner: None,
            deferred_projections: Vec::new(),
        }
    }

    fn run(mut self, program: &Program) -> OwnershipAnalysis {
        self.statements(&program.statements);
        OwnershipAnalysis {
            diagnostics: self.diagnostics,
            generic_diagnostics: self.generic_diagnostics,
            deferred_projections: self.deferred_projections,
            early_drops: self.early_drops,
        }
    }

    fn statements(&mut self, statements: &[Stmt]) {
        for statement in statements {
            self.statement(statement);
            self.release_dead_bindings_after(statement.span());
        }
    }

    fn statement(&mut self, statement: &Stmt) {
        match statement {
            Stmt::Module {
                name,
                statements: Some(statements),
                ..
            } => {
                self.module_path.push(name.clone());
                let enclosing = self.snapshot();
                self.statements(statements);
                self.restore(enclosing);
                self.module_path.pop();
            }
            Stmt::Module {
                name, name_span, ..
            } => self.define(name, *name_span, false),
            Stmt::Use { imports, .. } => {
                for import in imports {
                    if let Some(name) = import.binding_name() {
                        let data = self
                            .declaration_types
                            .data_path(&import.path.join("::"), &self.module_path)
                            .map(|(_, item)| item.mutable);
                        self.define(
                            name,
                            import.alias_span.unwrap_or(import.name_span),
                            data.unwrap_or(false),
                        );
                        self.lookup_mut(name).unwrap().module_data = data.is_some();
                        if self
                            .declaration_types
                            .variant(&import.path.join("::"), &self.module_path)
                            .is_some()
                            && let Some(binding) = self.lookup_mut(name)
                        {
                            binding.constructor = true;
                        }
                    }
                }
            }
            Stmt::Let {
                kind,
                pattern,
                type_annotation: _,
                initializer,
                else_branch,
                span,
            } => {
                if *kind != crate::ast::BindingKind::Local {
                    if let Some((name, name_span, mutable)) = pattern.simple_binding() {
                        self.define(name, name_span, mutable);
                        self.lookup_mut(name).unwrap().module_data = true;
                    }
                    return;
                }
                let value = self.expression(initializer);
                if let Some(else_branch) = else_branch {
                    let before_else = self.snapshot();
                    self.remove_in_flight(&value.loans);
                    let else_value = self.block(else_branch);
                    self.discard(else_value);
                    let else_state = self.snapshot();
                    self.restore(before_else);
                    self.merge_captured_scopes(&[else_state]);
                }
                let resolved_pattern = self.expression_types.pattern(pattern);
                if else_branch.is_none()
                    && let Some((name, name_span, mutable)) = resolved_pattern.simple_binding()
                    && (mutable
                        || self
                            .declaration_types
                            .variant(name, &self.module_path)
                            .is_none())
                {
                    if self.scopes.len() == 1 && value.contains_reference() {
                        self.diagnostic("references cannot be stored in global bindings", *span);
                    } else if value.reference_region.is_some_and(|region| {
                        !self
                            .regions
                            .outlives(region, self.scopes.last().expect("scope exists").region)
                    }) {
                        self.diagnostic(
                            "reference cannot outlive its source in this binding",
                            *span,
                        );
                    }
                    if value.contains_reference()
                        && self
                            .scopes
                            .last()
                            .is_some_and(|scope| scope.captured_by_function)
                    {
                        self.diagnostic(
                            "a reference cannot be introduced into a scope captured by a local function",
                            *span,
                        );
                    }
                    let loans = value.loans.clone();
                    self.remove_in_flight(&value.loans);
                    self.define_with_region(
                        name,
                        name_span,
                        mutable,
                        value.reference_region,
                        loans,
                    );
                } else {
                    let loans = value.loans.clone();
                    self.remove_in_flight(&value.loans);
                    let bound_reference =
                        self.pattern(resolved_pattern, value.reference_region, &loans);
                    if bound_reference {
                        if self.scopes.len() == 1 {
                            self.diagnostic(
                                "references cannot be stored in global bindings",
                                *span,
                            );
                        } else if value.reference_region.is_some_and(|region| {
                            !self
                                .regions
                                .outlives(region, self.scopes.last().expect("scope exists").region)
                        }) {
                            self.diagnostic(
                                "reference cannot outlive its source in this binding",
                                *span,
                            );
                        }
                        if self
                            .scopes
                            .last()
                            .is_some_and(|scope| scope.captured_by_function)
                        {
                            self.diagnostic(
                                "a reference cannot be introduced into a scope captured by a local function",
                                *span,
                            );
                        }
                    }
                }
            }
            Stmt::Function {
                generic_parameters,
                attributes,
                name,
                name_span,
                parameters,
                body,
                ..
            } => {
                self.define(name, *name_span, false);
                if crate::ast::has_compiler_internal_attribute(attributes) {
                    return;
                }
                for scope in &mut self.scopes {
                    scope.captured_by_function = true;
                }
                if self.has_visible_local_reference() {
                    self.diagnostic("functions cannot capture local references", body.span);
                }
                let previous = self.assume_generics(generic_parameters.iter());
                let previous_owner = self.deferred_owner.clone();
                if !generic_parameters.is_empty() {
                    self.deferred_owner =
                        Some(deferred_permissions::PendingOwner::Function(*name_span));
                }
                self.function(
                    parameters
                        .iter()
                        .map(|parameter| (&parameter.name, parameter.span, parameter.mutable)),
                    body,
                );
                self.deferred_owner = previous_owner;
                self.generic_assumptions = previous;
            }
            Stmt::Struct { fields, .. } => {
                for field in fields {
                    if field.type_annotation.contains_reference() {
                        self.diagnostic(
                            "struct fields cannot contain local references",
                            field.span,
                        );
                    }
                }
            }
            Stmt::Enum { variants, .. } => {
                for variant in variants {
                    match variant {
                        EnumVariant::Unit { .. } => {}
                        EnumVariant::Tuple { fields, span, .. } => {
                            if fields.iter().any(Type::contains_reference) {
                                self.diagnostic(
                                    "enum fields cannot contain local references",
                                    *span,
                                );
                            }
                        }
                        EnumVariant::Record { fields, .. } => {
                            for field in fields {
                                if field.type_annotation.contains_reference() {
                                    self.diagnostic(
                                        "enum fields cannot contain local references",
                                        field.span,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            Stmt::Impl {
                trait_name,
                methods,
                generic_parameters,
                span,
                ..
            } => {
                for method in methods {
                    if crate::ast::has_compiler_internal_attribute(&method.attributes) {
                        continue;
                    }
                    let previous = self.assume_generics(
                        generic_parameters.iter().chain(&method.generic_parameters),
                    );
                    let previous_owner = self.deferred_owner.clone();
                    self.deferred_owner = (!generic_parameters.is_empty()
                        || !method.generic_parameters.is_empty())
                    .then(|| deferred_permissions::PendingOwner::Method {
                        source_method: crate::semantic::SourceMethodId::new(
                            *span,
                            trait_name.as_deref().unwrap_or_default(),
                            &method.name,
                        ),
                        name_span: method.name_span,
                    });
                    self.function(
                        method
                            .parameters
                            .iter()
                            .map(|parameter| (&parameter.name, parameter.span, parameter.mutable)),
                        &method.body,
                    );
                    self.deferred_owner = previous_owner;
                    self.generic_assumptions = previous;
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                let condition_val = self.expression(condition);
                self.discard(condition_val);
                let snapshot = self.snapshot();
                self.break_states.push(Vec::new());
                self.block(body);
                self.break_states.pop();
                let body_state = self.snapshot();
                self.restore(snapshot.clone());
                if self.merge_binding_loans(std::slice::from_ref(&body_state)) {
                    // Re-check once with loop-carried outer binding loans merged in.
                    let cond2 = self.expression(condition);
                    self.discard(cond2);
                    let before_second = self.diagnostics.len();
                    let _ = before_second;
                    self.break_states.push(Vec::new());
                    self.block(body);
                    self.break_states.pop();
                    self.restore(snapshot);
                    self.merge_binding_loans(std::slice::from_ref(&body_state));
                }
                self.merge_captured_scopes(&[body_state]);
            }
            Stmt::WhileLet {
                pattern,
                value,
                body,
                ..
            } => {
                let before_value = self.snapshot();
                let scrutinee = self.expression(value);
                let pattern_region = scrutinee.reference_region;
                let scrutinee_loans = scrutinee.loans.clone();
                let after_value = self.snapshot();
                self.break_states.push(Vec::new());
                self.push_scope();
                let resolved_pattern = self.expression_types.pattern(pattern);
                self.pattern(resolved_pattern, pattern_region, &scrutinee_loans);
                if self
                    .scopes
                    .last()
                    .is_some_and(|scope| scope.bindings.is_empty())
                {
                    self.remove_in_flight(&scrutinee_loans);
                }
                self.statements(&body.statements);
                self.pop_scope();
                self.break_states.pop();
                let body_state = self.snapshot();
                self.restore(after_value);
                self.discard(scrutinee);
                let post_loop = self.snapshot();
                if self.merge_binding_loans(std::slice::from_ref(&body_state)) {
                    self.restore(before_value);
                    self.merge_binding_loans(std::slice::from_ref(&body_state));
                    let scrutinee2 = self.expression(value);
                    let pattern_region2 = scrutinee2.reference_region;
                    let scrutinee_loans2 = scrutinee2.loans.clone();
                    self.break_states.push(Vec::new());
                    self.push_scope();
                    self.pattern(resolved_pattern, pattern_region2, &scrutinee_loans2);
                    if self
                        .scopes
                        .last()
                        .is_some_and(|scope| scope.bindings.is_empty())
                    {
                        self.remove_in_flight(&scrutinee_loans2);
                    }
                    self.statements(&body.statements);
                    self.pop_scope();
                    self.break_states.pop();
                    self.discard(scrutinee2);
                    self.restore(post_loop);
                    self.merge_binding_loans(std::slice::from_ref(&body_state));
                }
                self.merge_captured_scopes(&[body_state]);
            }
            Stmt::Loop { body, .. } => {
                let snapshot = self.snapshot();
                self.break_states.push(Vec::new());
                self.block(body);
                let breaks = self.break_states.pop().expect("loop state exists");
                let body_state = self.snapshot();
                self.restore(snapshot.clone());
                if self.merge_binding_loans(std::slice::from_ref(&body_state)) {
                    self.break_states.push(Vec::new());
                    self.block(body);
                    self.break_states.pop();
                    self.restore(snapshot);
                    self.merge_binding_loans(std::slice::from_ref(&body_state));
                }
                self.merge_moved(&breaks);
                self.merge_binding_loans(&breaks);
                self.merge_captured_scopes(&breaks);
                self.merge_captured_scopes(&[body_state]);
            }
            Stmt::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                let iterable_val = self.expression(iterable);
                let iter_region = iterable_val.reference_region;
                let iter_loans = iterable_val.loans.clone();
                // Keep iterator borrows active across the entire loop body!
                let snapshot = self.snapshot();
                self.break_states.push(Vec::new());
                self.push_scope();
                let resolved_pattern = self.expression_types.pattern(pattern);
                if let Some((binding, binding_span, mutable)) = resolved_pattern.simple_binding()
                    && (mutable
                        || self
                            .declaration_types
                            .variant(binding, &self.module_path)
                            .is_none())
                {
                    self.define_with_region(
                        binding,
                        binding_span,
                        mutable,
                        iter_region,
                        iter_loans.clone(),
                    );
                } else {
                    self.pattern(resolved_pattern, iter_region, &iter_loans);
                }
                self.statements(&body.statements);
                self.pop_scope();
                self.break_states.pop();
                let body_state = self.snapshot();
                self.restore(snapshot);
                self.merge_binding_loans(std::slice::from_ref(&body_state));
                self.merge_captured_scopes(&[body_state]);
                self.discard(iterable_val);
            }
            Stmt::Return { value, span } => {
                if let Some(value) = value {
                    let result = self.expression(value);
                    self.check_return(&result, *span);
                    self.discard(result);
                }
            }
            Stmt::Break { value, span } => {
                if let Some(value) = value {
                    let result = self.expression(value);
                    if result.contains_reference() {
                        self.diagnostic("references cannot escape a loop through `break`", *span);
                    }
                    self.discard(result);
                }
                let state = self.snapshot();
                if let Some(states) = self.break_states.last_mut() {
                    states.push(state);
                }
            }
            Stmt::Expr { expression, .. } => {
                let value = self.expression(expression);
                self.discard(value);
            }
            Stmt::Continue { .. } | Stmt::TypeAlias { .. } | Stmt::Trait { .. } => {}
        }
    }

    fn function<'b>(
        &mut self,
        parameters: impl Iterator<Item = (&'b String, Span, bool)>,
        body: &Block,
    ) {
        let snapshot = self.snapshot();
        let destination = self.scopes.last().expect("scope exists").region;
        self.push_scope();
        self.return_destinations.push(destination);
        for (name, span, mutable) in parameters {
            let parameter_region = self
                .binding_types
                .get(&span)
                .filter(|ty| ty.contains_reference())
                .map(|_| Regions::ROOT);
            self.define_with_region(name, span, mutable, parameter_region, Vec::new());
        }
        let last = body.statements.len().saturating_sub(1);
        for (index, statement) in body.statements.iter().enumerate() {
            if index == last
                && let Stmt::Expr {
                    expression,
                    terminated: false,
                } = statement
            {
                let value = self.expression(expression);
                self.check_return(&value, expression.span());
                self.discard(value);
                continue;
            }
            self.statement(statement);
            self.release_dead_bindings_after(statement.span());
        }
        self.pop_scope();
        self.return_destinations.pop();
        self.restore(snapshot);
    }

    fn block(&mut self, block: &Block) -> ExpressionValue {
        self.push_scope();
        let last = block.statements.len().saturating_sub(1);
        let mut result = ExpressionValue::default();
        for (index, statement) in block.statements.iter().enumerate() {
            if index == last
                && let Stmt::Expr {
                    expression,
                    terminated: false,
                } = statement
            {
                result = self.expression(expression);
                continue;
            }
            self.statement(statement);
            self.release_dead_bindings_after(statement.span());
        }
        let parent_region = self.scopes.last().expect("scope exists").region;
        let valid = result
            .reference_region
            .is_none_or(|region| self.regions.outlives(region, parent_region));
        if !valid {
            self.diagnostic("reference cannot escape its local block", block.span);
        }
        if !valid {
            self.discard(result);
            result = ExpressionValue::default();
        }
        self.pop_scope();
        result
    }

    fn pattern(
        &mut self,
        pattern: &Pattern,
        reference_region: Option<RegionId>,
        inherited_loans: &[LoanId],
    ) -> bool {
        match pattern {
            Pattern::Binding {
                name,
                mutable,
                span,
            } => {
                if *mutable
                    || self
                        .declaration_types
                        .variant(name, &self.module_path)
                        .is_none()
                {
                    let ty = self
                        .binding_types
                        .get(span)
                        .cloned()
                        .unwrap_or(Type::Unknown);
                    let carries_borrow = ty.contains_reference() || may_carry_borrow(&ty);
                    let loans = if carries_borrow {
                        inherited_loans.to_vec()
                    } else {
                        Vec::new()
                    };
                    let region = if carries_borrow {
                        reference_region
                    } else {
                        None
                    };
                    self.define_with_region(name, *span, *mutable, region, loans);
                    region.is_some()
                } else {
                    false
                }
            }
            Pattern::At {
                name,
                name_span,
                mutable,
                pattern: sub,
                ..
            } => {
                let ty = self
                    .binding_types
                    .get(name_span)
                    .cloned()
                    .unwrap_or(Type::Unknown);
                if matches!(ty, Type::Reference { mutable: true, .. })
                    && self.pattern_has_binding(sub)
                {
                    self.diagnostic(
                        format!(
                            "cannot bind `{name}` as mutable reference alongside inner pattern bindings"
                        ),
                        *name_span,
                    );
                } else if !matches!(ty, Type::Reference { .. })
                    && ty != Type::Unknown
                    && !self.is_copy(&ty)
                    && self.pattern_has_non_copy_binding(sub)
                {
                    self.diagnostic(
                        format!(
                            "cannot bind `{name}` by move while also binding non-Copy subpatterns"
                        ),
                        *name_span,
                    );
                }
                let carries_borrow = ty.contains_reference() || may_carry_borrow(&ty);
                let loans = if carries_borrow {
                    inherited_loans.to_vec()
                } else {
                    Vec::new()
                };
                let region = if carries_borrow {
                    reference_region
                } else {
                    None
                };
                self.define_with_region(name, *name_span, *mutable, region, loans);
                let sub_ref = self.pattern(sub, reference_region, inherited_loans);
                region.is_some() || sub_ref
            }
            Pattern::Or { patterns, .. } => {
                if let Some((first, rest)) = patterns.split_first() {
                    let base_bindings = self
                        .scopes
                        .last()
                        .map(|s| s.bindings.clone())
                        .unwrap_or_default();
                    let base_shadowed = self
                        .scopes
                        .last()
                        .map(|s| s.shadowed.clone())
                        .unwrap_or_default();
                    let mut bound_ref = false;
                    for alt in rest {
                        bound_ref |= self.pattern(alt, reference_region, inherited_loans);
                        if let Some(scope) = self.scopes.last_mut() {
                            scope.bindings = base_bindings.clone();
                            scope.shadowed = base_shadowed.clone();
                        }
                    }
                    bound_ref |= self.pattern(first, reference_region, inherited_loans);
                    bound_ref
                } else {
                    false
                }
            }
            Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
                let mut bound_ref = false;
                for element in elements {
                    bound_ref |= self.pattern(element, reference_region, inherited_loans);
                }
                bound_ref
            }
            Pattern::TupleVariant { fields, .. } => {
                let mut bound_ref = false;
                for field in fields {
                    bound_ref |= self.pattern(field, reference_region, inherited_loans);
                }
                bound_ref
            }
            Pattern::Record { fields, .. } => {
                let mut bound_ref = false;
                for (_, field) in fields {
                    bound_ref |= self.pattern(field, reference_region, inherited_loans);
                }
                bound_ref
            }
            _ => false,
        }
    }

    fn place_path(&self, expression: &Expr) -> Option<PlacePath> {
        let expr_types = self.expression_types;
        let declarations = self.declaration_types;
        let assumptions = &self.generic_assumptions;
        let module_path = &self.module_path;
        build_place_path(
            expression,
            |name| {
                self.lookup(name)
                    .filter(|b| !b.module_data)
                    .map(|b| (b.span, &b.ty))
            },
            |expr| self.data_place(expr).map(|(path, _)| path.to_owned()),
            &|expr| expr_types.get(expr),
            &|ty| {
                let resolved = declarations.resolve(&ty.substitute(assumptions), module_path);
                declarations.deref_target(&resolved)
            },
            &|ty, field| {
                let resolved = declarations.resolve(&ty.substitute(assumptions), module_path);
                declarations.has_direct_field(&resolved, field)
            },
        )
    }

    fn take_variable(&mut self, name: &str, expression: &Expr) -> ExpressionValue {
        if self.check_data_move(expression) {
            if let Some(path) = self.place_path(expression) {
                self.check_access(&path, AccessKind::Read, Some(expression), expression.span());
            }
            return self.typed_value(expression);
        }
        let span = expression.span();
        let Some(binding) = self.lookup(name).cloned() else {
            return self.typed_value(expression);
        };
        let path = PlacePath::local(binding.span, name);
        let is_copy = binding.constructor || self.is_copy(&binding.ty);
        if binding.moved {
            self.diagnostic(format!("use of moved value `{name}`"), span);
        } else if !binding.moved_places.is_empty() {
            self.diagnostic(format!("use of partially moved value `{name}`"), span);
        } else if is_copy {
            self.check_access(&path, AccessKind::Read, Some(expression), span);
        } else if binding.guard_read_only {
            self.diagnostic(
                format!("cannot move pattern binding `{name}` in a match guard"),
                span,
            );
        } else {
            let conflicted = self.check_access(&path, AccessKind::Move, Some(expression), span);
            if !conflicted && let Some(binding_mut) = self.lookup_mut(name) {
                binding_mut.moved = true;
            }
        }
        let has_borrow = binding.ty.contains_reference()
            || binding.reference_region.is_some()
            || !binding.loans.is_empty();
        let loans = if has_borrow {
            let carried = binding.loans.clone();
            self.push_in_flight(&carried);
            carried
        } else {
            Vec::new()
        };
        ExpressionValue {
            reference_region: if has_borrow {
                binding.reference_region
            } else {
                None
            },
            loans,
        }
    }

    fn repeatable_callee(&self, callee: &Expr) -> bool {
        let Some(ty) = self.expression_types.get(callee) else {
            return false;
        };
        let ty = self
            .declaration_types
            .resolve(&ty.substitute(&self.generic_assumptions), &self.module_path);
        let Type::BoundVariable { bounds, .. } = ty else {
            return false;
        };
        bounds.iter().any(|bound| {
            matches!(bound, Type::Named { name, .. }
                if !self.declaration_types.is_declared_type(name)
                    && rils_builtins::callable_trait_kind(name).is_some_and(|kind| kind.is_repeatable()))
        })
    }

    fn borrow_place(
        &mut self,
        target: &Expr,
        mutable: bool,
        span: Span,
        context_expr: Option<&Expr>,
    ) -> ExpressionValue {
        if let Some(value) = self.borrow_data(target, mutable, span, context_expr) {
            return value;
        }
        let Some((root, _)) = place_root(target) else {
            if !mutable {
                let mut value = self.projection_inputs(target);
                let local_region = self.scopes.last().expect("scope exists").region;
                let mut out = context_expr
                    .map(|expr| self.typed_value(expr))
                    .unwrap_or_else(|| self.typed_value(target));
                out.reference_region = Some(match value.reference_region {
                    Some(inner) => self.shorter_region(local_region, inner),
                    None => local_region,
                });
                out.loans.append(&mut value.loans);
                return out;
            }
            return self.typed_value(target);
        };
        self.comparison_indices(target);
        if let Some(binding) = self.lookup(&root).cloned() {
            if binding.moved {
                self.diagnostic(format!("cannot reference moved value `{root}`"), span);
            }
            if let Some((_, place)) = place_key(target)
                && binding
                    .moved_places
                    .iter()
                    .any(|moved| places_overlap(moved, &place))
            {
                self.diagnostic(
                    format!("cannot reference moved place `{root}{place}`"),
                    span,
                );
            }
            if mutable && binding.guard_read_only {
                self.diagnostic(
                    format!(
                        "cannot mutably borrow or modify pattern binding `{root}` in a match guard"
                    ),
                    span,
                );
            } else if mutable && !self.place_allows_mutation(target, binding.mutable) {
                self.diagnostic(
                    format!("cannot mutably reference immutable variable `{root}`"),
                    span,
                );
            }
        }
        let Some(path) = self.place_path(target) else {
            let mut out = context_expr
                .map(|expr| self.typed_value(expr))
                .unwrap_or_else(|| self.typed_value(target));
            if !mutable {
                let local_region = self.scopes.last().expect("scope exists").region;
                out.reference_region = Some(match out.reference_region {
                    Some(inner) => self.shorter_region(local_region, inner),
                    None => local_region,
                });
            }
            return out;
        };
        let access = if mutable {
            AccessKind::BorrowMut
        } else {
            AccessKind::BorrowShared
        };
        self.check_access(&path, access, context_expr.or(Some(target)), span);

        let root_binding = self.lookup(&root).cloned();
        let region = root_binding
            .as_ref()
            .and_then(|binding| {
                // Dereferencing through a reference binding inherits the referent's region;
                // taking `&r` directly (without deref) borrows `r`'s own stack slot!
                if path.starts_with_deref() {
                    binding.reference_region
                } else {
                    None
                }
            })
            .or_else(|| {
                self.binding_scope(&root)
                    .map(|index| self.scopes[index].region)
            })
            .unwrap_or(Regions::ROOT);

        let loan_id = self.alloc_loan(path.clone(), mutable, region);
        let mut carried_loans = vec![loan_id];
        // Borrowing or reborrowing a local that itself holds loans (e.g. `r2 = &mut *r1`,
        // `rr = &r1`, or `h = &holder`) propagates its upstream loans so the original targets
        // stay borrowed even if the intermediate binding is not directly mentioned again.
        if let Some(binding) = root_binding
            && !binding.loans.is_empty()
        {
            extend_unique_loans(&mut carried_loans, binding.loans);
        }
        self.push_in_flight(&carried_loans);
        ExpressionValue {
            reference_region: Some(region),
            loans: carried_loans,
        }
    }

    fn implicit_reborrow_place(&mut self, expression: &Expr, mutable: bool) -> ExpressionValue {
        let span = expression.span();
        if let Some((root, _)) = place_root(expression) {
            self.comparison_indices(expression);
            if let Some(binding) = self.lookup(&root).cloned() {
                if mutable && binding.guard_read_only {
                    self.diagnostic(
                        format!(
                            "cannot mutably borrow or modify pattern binding `{root}` in a match guard"
                        ),
                        span,
                    );
                }
                if binding.moved {
                    self.diagnostic(format!("use of moved value `{root}`"), span);
                }
                if let Some((_, place)) = place_key(expression)
                    && !place.is_empty()
                    && binding
                        .moved_places
                        .iter()
                        .any(|moved| places_overlap(moved, &place))
                {
                    self.diagnostic(format!("use of moved place `{root}{place}`"), span);
                }
            }
        }
        if mutable
            && matches!(
                self.expression_types.get(expression),
                Some(Type::Reference { mutable: false, .. })
            )
        {
            self.diagnostic("cannot mutably borrow through an immutable reference", span);
        }
        let root_binding = place_root(expression).and_then(|(root, _)| self.lookup(&root).cloned());
        // Static references (e.g. `let s = "lit";` with `reference_region == None`) reborrow
        // as immutable `&str` without tying their lifetime to the local binding slot `s`.
        if !mutable
            && root_binding
                .as_ref()
                .is_some_and(|b| b.reference_region.is_none() && b.loans.is_empty())
            && matches!(
                self.expression_types.get(expression),
                Some(Type::Reference { mutable: false, .. })
            )
        {
            if let Some(binding_path) = self.place_path(expression) {
                self.check_access(&binding_path, AccessKind::Read, Some(expression), span);
            }
            return ExpressionValue::default();
        }
        let Some(mut path) = self.place_path(expression) else {
            return self.expression_raw(expression);
        };
        path.elems.push(PlaceElem::Deref);
        let access = if mutable {
            AccessKind::BorrowMut
        } else {
            AccessKind::BorrowShared
        };
        self.check_access(&path, access, Some(expression), span);

        let region = root_binding
            .as_ref()
            .and_then(|b| b.reference_region)
            .or_else(|| {
                place_root(expression)
                    .and_then(|(root, _)| self.binding_scope(&root))
                    .map(|idx| self.scopes[idx].region)
            })
            .unwrap_or(Regions::ROOT);

        let loan_id = self.alloc_loan(path, mutable, region);
        let mut carried_loans = vec![loan_id];
        if let Some(binding) = root_binding {
            extend_unique_loans(&mut carried_loans, binding.loans);
        }
        self.push_in_flight(&carried_loans);
        ExpressionValue {
            reference_region: Some(region),
            loans: carried_loans,
        }
    }

    fn read_place(&mut self, expression: &Expr) {
        if let Some((root, place)) = place_key(expression)
            && let Some(binding) = self.lookup(&root)
        {
            if binding.moved {
                self.diagnostic(format!("use of moved value `{root}`"), expression.span());
            } else if !place.is_empty()
                && binding
                    .moved_places
                    .iter()
                    .any(|moved| places_overlap(moved, &place))
            {
                self.diagnostic(
                    format!("use of moved place `{root}{place}`"),
                    expression.span(),
                );
            }
        }
        if let Some(path) = self.place_path(expression) {
            self.check_access(&path, AccessKind::Read, Some(expression), expression.span());
        }
    }

    fn move_place(&mut self, expression: &Expr) {
        if self.check_data_move(expression) {
            return;
        }
        let Some((root, place)) = place_key(expression) else {
            return;
        };
        if place.is_empty() {
            return;
        }
        if let Some(binding) = self.lookup(&root)
            && binding.guard_read_only
        {
            self.diagnostic(
                format!("cannot move pattern binding `{root}` in a match guard"),
                expression.span(),
            );
            return;
        }
        if let Some(path) = self.place_path(expression) {
            if self.check_access(&path, AccessKind::Move, Some(expression), expression.span()) {
                return;
            }
            if path.elems.iter().any(|e| matches!(e, PlaceElem::Deref)) {
                // Moving a non-Copy field through a reference is rejected at runtime/type level;
                // do not mark the reference binding itself partially moved.
                return;
            }
        }
        if let Some(binding) = self.lookup_mut(&root) {
            binding.moved_places.insert(place);
        }
    }

    fn assign_place(
        &mut self,
        target: &Expr,
        reference_region: Option<RegionId>,
        new_loans: Vec<LoanId>,
        span: Span,
    ) {
        if self.assign_data(target, reference_region, span) {
            return;
        }
        match target {
            Expr::Variable { name, .. } => {
                let scope_index = self.binding_scope(name);
                if let Some(binding) = self.lookup(name).cloned() {
                    if !binding.mutable {
                        self.diagnostic(
                            format!("cannot assign to immutable variable `{name}`"),
                            span,
                        );
                    }
                    let path = PlacePath::local(binding.span, name);
                    self.check_access(&path, AccessKind::Write, Some(target), span);
                }
                if reference_region.is_some()
                    && scope_index
                        .is_some_and(|index| index == 0 || self.scopes[index].captured_by_function)
                {
                    let message = if scope_index == Some(0) {
                        "references cannot be stored in global bindings"
                    } else {
                        "a reference cannot be introduced into a scope captured by a local function"
                    };
                    self.diagnostic(message, span);
                } else if reference_region.is_some_and(|source| {
                    scope_index.is_some_and(|index| {
                        !self.regions.outlives(source, self.scopes[index].region)
                    })
                }) {
                    self.diagnostic("reference cannot escape its local scope", span);
                }
                if let Some(binding) = self.lookup_mut(name) {
                    binding.moved = false;
                    binding.moved_places.clear();
                    binding.early_dropped = false;
                    let has_borrow = binding.ty.contains_reference()
                        || reference_region.is_some()
                        || !new_loans.is_empty();
                    binding.reference_region = if has_borrow { reference_region } else { None };
                    binding.loans = if has_borrow { new_loans } else { Vec::new() };
                }
            }
            Expr::Unary {
                operator: UnaryOp::Dereference,
                operand,
                ..
            } => {
                let immutable = if let Some((root, _)) = place_root(target) {
                    self.lookup(&root)
                        .is_some_and(|binding| !self.place_allows_mutation(target, binding.mutable))
                } else {
                    self.expression_types.get(operand).is_some_and(|ty| {
                        let resolved = self
                            .declaration_types
                            .resolve(&ty.substitute(&self.generic_assumptions), &self.module_path);
                        match resolved {
                            Type::Reference { mutable: false, .. } => true,
                            Type::Reference { mutable: true, .. } => false,
                            other => {
                                self.declaration_types.deref_target(&other).is_some()
                                    && !self.declaration_types.implements_deref_mut(&other)
                            }
                        }
                    })
                };
                if let Some((root, _)) = place_root(target)
                    && self
                        .lookup(&root)
                        .is_some_and(|binding| binding.guard_read_only)
                {
                    self.diagnostic(
                        format!(
                            "cannot mutably borrow or modify pattern binding `{root}` in a match guard"
                        ),
                        span,
                    );
                } else if immutable {
                    self.diagnostic(
                        "cannot assign through immutable reference (shared reference blocks mutable reference)",
                        span,
                    );
                }
                if place_root(operand).is_some() {
                    self.comparison_indices(operand);
                    if let Some(path) = self.place_path(target) {
                        self.check_access(&path, AccessKind::Write, Some(target), span);
                    }
                    self.read_moved_only(operand);
                } else {
                    let operand = self.expression(operand);
                    self.discard(operand);
                }
            }
            _ => {
                if let Some((root, _)) = place_root(target)
                    && self
                        .lookup(&root)
                        .is_some_and(|binding| !self.place_allows_mutation(target, binding.mutable))
                {
                    self.diagnostic(
                        format!("cannot assign through immutable place `{root}`"),
                        span,
                    );
                }
                self.comparison_indices(target);
                self.read_assignment_place(target);
                if let Some(path) = self.place_path(target) {
                    self.check_access(&path, AccessKind::Write, Some(target), span);
                }
                if let Some((root, place)) = place_key(target)
                    && !place.is_empty()
                    && let Some(binding) = self.lookup_mut(&root)
                {
                    binding
                        .moved_places
                        .retain(|moved| !places_overlap(moved, &place));
                    if !new_loans.is_empty()
                        && (binding.ty.contains_reference() || may_carry_borrow(&binding.ty))
                    {
                        extend_unique_loans(&mut binding.loans, new_loans);
                    }
                }
            }
        }
    }

    fn read_moved_only(&mut self, expression: &Expr) {
        if let Some((root, place)) = place_key(expression)
            && let Some(binding) = self.lookup(&root)
        {
            if binding.moved {
                self.diagnostic(format!("use of moved value `{root}`"), expression.span());
            } else if !place.is_empty()
                && binding
                    .moved_places
                    .iter()
                    .any(|moved| places_overlap(moved, &place))
            {
                self.diagnostic(
                    format!("use of moved place `{root}{place}`"),
                    expression.span(),
                );
            }
        }
    }

    fn read_assignment_place(&mut self, expression: &Expr) {
        let Some((root, place)) = place_key(expression) else {
            return;
        };
        let Some(binding) = self.lookup(&root) else {
            return;
        };
        if binding.moved {
            self.diagnostic(format!("use of moved value `{root}`"), expression.span());
            return;
        }
        if binding.moved_places.iter().any(|moved| {
            place
                .strip_prefix(moved)
                .is_some_and(|suffix| suffix.starts_with('.'))
        }) {
            self.diagnostic(
                format!("use of partially moved place `{root}{place}`"),
                expression.span(),
            );
        }
    }

    fn typed_value(&self, _expression: &Expr) -> ExpressionValue {
        ExpressionValue {
            reference_region: None,
            loans: Vec::new(),
        }
    }

    fn shorter_region(&self, left: RegionId, right: RegionId) -> RegionId {
        if self.regions.outlives(left, right) {
            right
        } else {
            left
        }
    }

    fn check_return(&mut self, value: &ExpressionValue, span: Span) {
        let Some(source) = value.reference_region else {
            return;
        };
        let destination = self
            .return_destinations
            .last()
            .copied()
            .unwrap_or(Regions::ROOT);
        if !self.regions.outlives(source, destination) {
            self.diagnostic("references cannot be returned from a function", span);
        }
    }

    fn define(&mut self, name: &str, span: Span, mutable: bool) {
        self.define_with_region(name, span, mutable, None, Vec::new());
    }

    fn define_with_region(
        &mut self,
        name: &str,
        span: Span,
        mutable: bool,
        reference_region: Option<RegionId>,
        loans: Vec<LoanId>,
    ) {
        let ty = self
            .binding_types
            .get(&span)
            .cloned()
            .unwrap_or(Type::Unknown);
        let has_reference =
            ty.contains_reference() || reference_region.is_some() || !loans.is_empty();
        let scope = self.scopes.last_mut().expect("scope exists");
        if let Some(previous) = scope.bindings.insert(
            name.into(),
            Binding {
                span,
                module_data: false,
                constructor: false,
                mutable,
                guard_read_only: false,
                ty,
                moved: false,
                moved_places: HashSet::new(),
                reference_region: if has_reference {
                    reference_region
                } else {
                    None
                },
                loans: if has_reference { loans } else { Vec::new() },
                early_dropped: false,
            },
        ) {
            scope.shadowed.push((name.into(), previous));
        }
    }

    fn assume_generics<'p>(
        &mut self,
        parameters: impl Iterator<Item = &'p crate::ast::GenericParameter>,
    ) -> HashMap<String, Type> {
        let previous = self.generic_assumptions.clone();
        for parameter in parameters {
            self.generic_assumptions.insert(
                parameter.name.clone(),
                Type::BoundVariable {
                    name: parameter.name.clone(),
                    bounds: parameter.bounds.clone(),
                },
            );
        }
        previous
    }

    fn is_copy(&self, ty: &Type) -> bool {
        if matches!(ty, Type::Unknown | Type::Associated { .. }) {
            return true;
        }
        let ty = self
            .declaration_types
            .resolve(&ty.substitute(&self.generic_assumptions), &self.module_path);
        self.declaration_types.implements_trait(&ty, "Copy")
    }

    fn pattern_has_binding(&self, pattern: &Pattern) -> bool {
        match pattern {
            Pattern::Binding { name, mutable, .. } => {
                *mutable
                    || self
                        .declaration_types
                        .variant(name, &self.module_path)
                        .is_none()
            }
            Pattern::At { .. } => true,
            Pattern::Or { patterns, .. } => patterns.iter().any(|p| self.pattern_has_binding(p)),
            Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
                elements.iter().any(|p| self.pattern_has_binding(p))
            }
            Pattern::TupleVariant { fields, .. } => {
                fields.iter().any(|p| self.pattern_has_binding(p))
            }
            Pattern::Record { fields, .. } => {
                fields.iter().any(|(_, p)| self.pattern_has_binding(p))
            }
            Pattern::Wildcard { .. }
            | Pattern::Rest { .. }
            | Pattern::Literal { .. }
            | Pattern::Path { .. } => false,
        }
    }

    fn pattern_has_non_copy_binding(&self, pattern: &Pattern) -> bool {
        match pattern {
            Pattern::Binding {
                name,
                mutable,
                span,
            } => {
                if !*mutable
                    && self
                        .declaration_types
                        .variant(name, &self.module_path)
                        .is_some()
                {
                    return false;
                }
                self.binding_types
                    .get(span)
                    .is_some_and(|ty| !self.is_copy(ty))
            }
            Pattern::At {
                name_span, pattern, ..
            } => {
                self.binding_types
                    .get(name_span)
                    .is_some_and(|ty| !self.is_copy(ty))
                    || self.pattern_has_non_copy_binding(pattern)
            }
            Pattern::Or { patterns, .. } => patterns
                .iter()
                .any(|p| self.pattern_has_non_copy_binding(p)),
            Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => elements
                .iter()
                .any(|p| self.pattern_has_non_copy_binding(p)),
            Pattern::TupleVariant { fields, .. } => {
                fields.iter().any(|p| self.pattern_has_non_copy_binding(p))
            }
            Pattern::Record { fields, .. } => fields
                .iter()
                .any(|(_, p)| self.pattern_has_non_copy_binding(p)),
            Pattern::Wildcard { .. }
            | Pattern::Rest { .. }
            | Pattern::Literal { .. }
            | Pattern::Path { .. } => false,
        }
    }
}

fn place_root(expression: &Expr) -> Option<(String, bool)> {
    match expression {
        Expr::Variable { name, .. } => Some((name.clone(), false)),
        Expr::Member { object, .. } | Expr::Index { object, .. } => {
            place_root(object).map(|(root, _)| (root, true))
        }
        Expr::Unary {
            operator: UnaryOp::Dereference,
            operand,
            ..
        } => place_root(operand),
        _ => None,
    }
}

fn place_key(expression: &Expr) -> Option<(String, String)> {
    match expression {
        Expr::Variable { name, .. } => Some((name.clone(), String::new())),
        Expr::Member { object, name, .. } => {
            place_key(object).map(|(root, path)| (root, format!("{path}.{name}")))
        }
        Expr::Unary {
            operator: UnaryOp::Dereference,
            operand,
            ..
        } => place_key(operand),
        _ => None,
    }
}

fn places_overlap(left: &str, right: &str) -> bool {
    left == right
        || left
            .strip_prefix(right)
            .is_some_and(|suffix| suffix.starts_with('.'))
        || right
            .strip_prefix(left)
            .is_some_and(|suffix| suffix.starts_with('.'))
}

fn callee_name(expression: &Expr) -> Option<&str> {
    match expression {
        Expr::Variable { name, .. } => Some(name),
        Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
            segments.last().map(String::as_str)
        }
        _ => None,
    }
}
