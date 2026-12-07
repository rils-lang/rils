use super::*;
use crate::ast::{BinaryOp, Pattern, UnaryOp};

impl Checker<'_> {
    pub(super) fn expression(
        &mut self,
        expression: &Expr,
        access: Access,
        state: &mut State,
    ) -> Facts {
        let facts = self.expression_value(expression, access, state);
        if access != Access::Projection {
            self.touch(expression, &facts, access, state);
        }
        if let Some(id) = self.id(expression)
            && let Some(kind) = facts.kind
        {
            self.expressions.insert(id, kind);
        }
        facts
    }
    fn expression_value(&mut self, expression: &Expr, access: Access, state: &mut State) -> Facts {
        match expression {
            Expr::Variable { .. }
            | Expr::Path { .. }
            | Expr::GenericPath { .. }
            | Expr::QualifiedPath { .. } => self.value(expression, state),
            Expr::Call {
                callee, arguments, ..
            } => {
                let callee_facts = if let Expr::Member { object, name, .. } = callee.as_ref()
                    && !self.declarations.has_field(&self.ty(object), name)
                    && name.parse::<usize>().is_err()
                {
                    let receiver = self.receiver_access(object, name, Some(arguments));
                    self.expression(object, receiver, state);
                    self.value(callee, state)
                } else {
                    let facts = self.expression(callee, Access::Shared, state);
                    if facts.kind == Some(CallableKind::Once) {
                        self.touch(
                            callee,
                            &Facts {
                                linear: true,
                                ..facts.clone()
                            },
                            Access::Owned,
                            state,
                        );
                    }
                    if self.is_capture(callee) {
                        self.effect = self.effect.min(facts.kind.unwrap_or(CallableKind::Once));
                    }
                    facts
                };
                let facts = arguments
                    .iter()
                    .map(|argument| self.expression(argument, Access::Owned, state))
                    .collect::<Vec<_>>();
                self.check_contracts(expression, callee, arguments, &facts);
                callee_facts
                    .targets
                    .iter()
                    .filter_map(|body| {
                        self.summaries
                            .get(body)
                            .map(|summary| summary.output.substitute(*body, &facts))
                    })
                    .reduce(|a, b| a.meet(&b))
                    .unwrap_or_default()
            }
            Expr::Assign { target, value, .. } => {
                let facts = self.expression(value, Access::Owned, state);
                self.expression(target, Access::Write, state);
                if let Expr::Variable { .. } = target.as_ref()
                    && let Some(id) = self.definition(target)
                {
                    self.bind(id, facts, state);
                } else if let Some(place) = self.place(target) {
                    state.consumed.retain(|old, _| !old.overlaps(&place));
                    if let Some(mut owner) = state.bindings.get_mut(&place.root) {
                        for field in &place.path {
                            owner = owner.fields.entry(field.clone()).or_default();
                        }
                        *owner = facts;
                    }
                }
                Facts::default()
            }
            Expr::Borrow {
                mutable, target, ..
            } => self.expression(
                target,
                if *mutable {
                    Access::Mutable
                } else {
                    Access::Shared
                },
                state,
            ),
            Expr::Member { object, name, .. } => {
                if self.declarations.has_field(&self.ty(object), name)
                    || name.parse::<usize>().is_ok()
                {
                    let owner = self.expression(object, Access::Projection, state);
                    owner.fields.get(name).cloned().unwrap_or_default()
                } else {
                    let receiver = self.receiver_access(object, name, None);
                    self.expression(object, receiver, state);
                    let kind = match receiver {
                        Access::Mutable => CallableKind::Mut,
                        Access::Shared => CallableKind::Shared,
                        Access::Owned if self.is_copy(&self.ty(object)) => CallableKind::Shared,
                        Access::Owned => CallableKind::Once,
                        Access::Projection | Access::Write => unreachable!(),
                    };
                    Facts {
                        kind: Some(kind),
                        linear: kind == CallableKind::Once,
                        ..Facts::default()
                    }
                }
            }
            Expr::Index { object, index, .. } => {
                let owner = self.expression(object, Access::Projection, state);
                self.expression(index, Access::Owned, state);
                owner
                    .fields
                    .values()
                    .cloned()
                    .reduce(|a, b| a.meet(&b))
                    .unwrap_or_default()
            }
            Expr::Tuple { elements, .. } | Expr::Array { elements, .. } => {
                let fields = elements
                    .iter()
                    .enumerate()
                    .map(|(i, value)| (i.to_string(), self.expression(value, Access::Owned, state)))
                    .collect();
                if let Expr::Array {
                    repeat: Some(repeat),
                    ..
                } = expression
                {
                    self.expression(repeat, Access::Owned, state);
                }
                Facts::aggregate(fields)
            }
            Expr::RecordLiteral { fields, .. } => Facts::aggregate(
                fields
                    .iter()
                    .map(|field| {
                        (
                            field.name.clone(),
                            self.expression(&field.value, Access::Owned, state),
                        )
                    })
                    .collect(),
            ),
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(condition, Access::Owned, state);
                let mut left = state.clone();
                let mut right = state.clone();
                let a = self.statements(&then_branch.statements, &mut left);
                let b = else_branch
                    .as_ref()
                    .map(|branch| self.expression(branch, access, &mut right))
                    .unwrap_or_default();
                let result = match (left.unreachable, right.unreachable) {
                    (false, true) => a,
                    (true, false) => b,
                    _ => a.meet(&b),
                };
                *state = State::merge(&[left, right]);
                result
            }
            Expr::Match { value, arms, .. } => {
                let value = self.expression(value, Access::Owned, state);
                let mut states = Vec::new();
                let mut facts = Vec::new();
                for arm in arms {
                    let mut branch = state.clone();
                    self.pattern(
                        self.types.arm_pattern(&self.registry.expressions, arm),
                        &value,
                        &mut branch,
                    );
                    if let Some(guard) = &arm.guard {
                        self.expression(guard, Access::Owned, &mut branch);
                    }
                    let result = self.expression(&arm.expression, access, &mut branch);
                    if !branch.unreachable {
                        facts.push(result);
                    }
                    states.push(branch);
                }
                *state = State::merge(&states);
                facts
                    .into_iter()
                    .reduce(|a, b| a.meet(&b))
                    .unwrap_or_default()
            }
            Expr::Block(block) => self.statements(&block.statements, state),
            Expr::Logical { left, right, .. } => {
                self.expression(left, Access::Owned, state);
                let before = state.clone();
                self.expression(right, Access::Owned, state);
                *state = State::merge(&[before, state.clone()]);
                Facts::default()
            }
            Expr::Binary {
                operator,
                left,
                right,
                ..
            } => {
                let access = if matches!(
                    operator,
                    BinaryOp::Equal
                        | BinaryOp::NotEqual
                        | BinaryOp::Less
                        | BinaryOp::LessEqual
                        | BinaryOp::Greater
                        | BinaryOp::GreaterEqual
                ) {
                    Access::Shared
                } else {
                    Access::Owned
                };
                self.expression(left, access, state);
                self.expression(right, access, state);
                Facts::default()
            }
            Expr::Range { start, end, .. } => {
                self.expression(start, Access::Owned, state);
                self.expression(end, Access::Owned, state);
                Facts::default()
            }
            Expr::Unary {
                operator: UnaryOp::Dereference,
                operand,
                ..
            } => self.expression(operand, Access::Projection, state),
            Expr::Unary { operand, .. }
            | Expr::Cast { operand, .. }
            | Expr::Try { operand, .. } => self.expression(operand, access, state),
            Expr::Literal { .. } => Facts::default(),
        }
    }
    fn pattern(&mut self, pattern: &Pattern, facts: &Facts, state: &mut State) {
        match pattern {
            Pattern::Binding { span, .. } => {
                if let Some(id) = self.definitions.resolution(*span) {
                    self.bind(id, facts.clone(), state);
                }
            }
            Pattern::At {
                name_span, pattern, ..
            } => {
                if let Some(id) = self.definitions.resolution(*name_span) {
                    self.bind(id, facts.clone(), state);
                }
                self.pattern(pattern, facts, state);
            }
            Pattern::Or { patterns, .. } => {
                for alt in patterns {
                    self.pattern(alt, facts, state);
                }
            }
            Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
                let empty = Facts::default();
                let mut rest_seen = false;
                for (i, pattern) in elements.iter().enumerate() {
                    if matches!(pattern, Pattern::Rest { .. }) {
                        rest_seen = true;
                        continue;
                    }
                    let child_facts = if rest_seen {
                        &empty
                    } else {
                        facts.fields.get(&i.to_string()).unwrap_or(&empty)
                    };
                    self.pattern(pattern, child_facts, state);
                }
            }
            Pattern::TupleVariant { fields, .. } => {
                for (i, pattern) in fields.iter().enumerate() {
                    self.pattern(
                        pattern,
                        facts
                            .fields
                            .get(&i.to_string())
                            .unwrap_or(&Facts::default()),
                        state,
                    );
                }
            }
            Pattern::Record { fields, .. } => {
                for (name, pattern) in fields {
                    self.pattern(
                        pattern,
                        facts.fields.get(name).unwrap_or(&Facts::default()),
                        state,
                    );
                }
            }
            _ => {}
        }
    }
    fn value(&self, expression: &Expr, state: &State) -> Facts {
        if crate::semantic::callee_span(expression)
            .and_then(|span| self.definitions.external_function(span))
            .is_some()
        {
            return Facts {
                kind: Some(CallableKind::Shared),
                ..Facts::default()
            };
        }
        if let Some(id) = self.definition(expression) {
            if let Some(facts) = state
                .bindings
                .get(&id)
                .or_else(|| self.previous_bindings.get(&id))
            {
                return facts.clone();
            }
            if let Some(body) = self.registry.names.get(&id) {
                return self.function_value(*body);
            }
            if self.definitions.definition(id).is_some_and(|definition| {
                matches!(
                    definition.kind,
                    crate::semantic::SymbolKind::Function | crate::semantic::SymbolKind::Variant
                )
            }) {
                return Facts {
                    kind: Some(CallableKind::Shared),
                    ..Facts::default()
                };
            }
        }
        Facts::default()
    }
    fn receiver_access(&self, object: &Expr, name: &str, arguments: Option<&[Expr]>) -> Access {
        let arguments = arguments.map(|arguments| {
            arguments
                .iter()
                .map(|argument| self.declarations.resolve(&self.ty(argument), &self.module))
                .collect::<Vec<_>>()
        });
        match self.declarations.member_receiver_mode(
            &self.declarations.resolve(&self.ty(object), &self.module),
            name,
            arguments.as_deref(),
        ) {
            Some(rils_builtins::ReceiverMode::Shared) => Access::Shared,
            Some(rils_builtins::ReceiverMode::Mutable) => Access::Mutable,
            _ => Access::Owned,
        }
    }
    fn is_copy(&self, ty: &Type) -> bool {
        self.declarations
            .trait_obligation(ty, &Type::named("core::clone::Copy"))
            == crate::semantic::TraitObligation::Satisfied
    }
    fn is_capture(&self, expression: &Expr) -> bool {
        let Some(body) = self.current else {
            return false;
        };
        let Some(Place { root: id, .. }) = self.place(expression) else {
            return false;
        };
        if self.registry.functions.get(&body).is_some_and(|function| {
            function
                .parameters
                .iter()
                .any(|parameter| self.definitions.resolution(parameter.span) == Some(id))
        }) {
            return false;
        }
        let Some(definition) = self.definitions.definition(id) else {
            return false;
        };
        matches!(
            definition.kind,
            crate::semantic::SymbolKind::Variable | crate::semantic::SymbolKind::Parameter
        ) && (definition.span.source != body.source
            || definition.span.start < body.start
            || definition.span.end > body.end)
    }
    fn touch(&mut self, expression: &Expr, facts: &Facts, access: Access, state: &mut State) {
        if self.is_capture(expression) {
            self.effect = self.effect.min(match access {
                Access::Mutable | Access::Write => CallableKind::Mut,
                Access::Owned if facts.linear || !self.is_copy(&self.ty(expression)) => {
                    CallableKind::Once
                }
                _ => CallableKind::Shared,
            });
        }
        if access == Access::Write {
            return;
        }
        if let Some(place) = self.place(expression) {
            if state.consumed.keys().any(|old| old.overlaps(&place)) {
                self.diagnostic(
                    "use of consumed callable value (FnOnce requires ownership)",
                    expression.span(),
                );
            } else if facts.linear && access == Access::Owned {
                state.consumed.insert(place, expression.span());
            }
        }
    }
    fn place(&self, expression: &Expr) -> Option<Place> {
        match expression {
            Expr::Variable { .. }
            | Expr::Path { .. }
            | Expr::GenericPath { .. }
            | Expr::QualifiedPath { .. } => Some(Place {
                root: self.definition(expression)?,
                path: Vec::new(),
            }),
            Expr::Member { object, name, .. }
                if self.declarations.has_field(&self.ty(object), name)
                    || name.parse::<usize>().is_ok() =>
            {
                let mut place = self.place(object)?;
                place.path.push(name.clone());
                Some(place)
            }
            Expr::Index { object, .. } => {
                let mut place = self.place(object)?;
                place.path.push("*".into());
                Some(place)
            }
            Expr::Unary {
                operator: UnaryOp::Dereference,
                operand,
                ..
            } => self.place(operand),
            _ => None,
        }
    }
}
