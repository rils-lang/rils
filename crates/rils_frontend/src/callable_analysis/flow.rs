use super::*;

impl Checker<'_> {
    pub(super) fn bind(&mut self, id: DefId, facts: Facts, state: &mut State) {
        state.consumed.retain(|place, _| place.root != id);
        state.bindings.insert(id, facts.clone());
        self.next_bindings
            .entry(id)
            .and_modify(|previous| *previous = previous.meet(&facts))
            .or_insert(facts);
    }
    pub(super) fn function_value(&self, body: Span) -> Facts {
        let kind = self
            .summaries
            .get(&body)
            .map_or(CallableKind::Once, |summary| summary.kind);
        Facts {
            kind: Some(kind),
            targets: vec![body],
            linear: kind == CallableKind::Once,
            ..Facts::default()
        }
    }
    pub(super) fn function(&mut self, function: &Function<'_>, outer: &State) {
        let saved = (
            self.current,
            self.effect,
            std::mem::take(&mut self.returns),
            std::mem::take(&mut self.loops),
            std::mem::replace(&mut self.module, function.module.clone()),
        );
        self.current = Some(function.body.span);
        self.effect = CallableKind::Shared;
        let mut state = outer.clone();
        state.unreachable = false;
        state.consumed.clear();
        for (index, parameter) in function.parameters.iter().enumerate() {
            if let Some(id) = self.definitions.resolution(parameter.span) {
                let param_ty = self.parameter_template_type(parameter, function);
                let mut facts = param_ty
                    .as_ref()
                    .map(|ty| self.facts_from_type(ty, &function.generics, &function.module, 0))
                    .unwrap_or_default();
                facts.parameter = parameter
                    .type_annotation
                    .as_ref()
                    .filter(|ty| {
                        matches!(
                            ty,
                            Type::Function { .. } | Type::Variable(_) | Type::BoundVariable { .. }
                        )
                    })
                    .map(|_| (function.body.span, index));
                self.bind(id, facts, &mut state);
            }
        }
        let tail = self.statements(&function.body.statements, &mut state);
        if !state.unreachable {
            self.returns.push(tail);
        }
        let output = self
            .returns
            .iter()
            .cloned()
            .reduce(|a, b| a.meet(&b))
            .unwrap_or_default();
        self.next_summaries.insert(
            function.body.span,
            Summary {
                kind: self.effect,
                output,
            },
        );
        (
            self.current,
            self.effect,
            self.returns,
            self.loops,
            self.module,
        ) = saved;
    }
    pub(super) fn parameter_template_type(
        &self,
        parameter: &Parameter,
        function: &Function<'_>,
    ) -> Option<Type> {
        let raw = parameter
            .type_annotation
            .clone()
            .or_else(|| (parameter.name == "self").then(|| Type::named("Self")))?;
        let substituted = match &function.owner_type {
            Some(owner) => crate::semantic::resolve_impl_self(&raw, owner),
            None => raw,
        };
        Some(self.declarations.resolve(&substituted, &function.module))
    }
    pub(super) fn facts_from_type(
        &self,
        ty: &Type,
        generics: &[GenericParameter],
        module: &[String],
        depth: usize,
    ) -> Facts {
        if depth >= 8 {
            return Facts::default();
        }
        match ty {
            Type::Reference { inner, .. } => {
                self.facts_from_type(inner, generics, module, depth + 1)
            }
            Type::Variable(_) | Type::BoundVariable { .. } => {
                let kind = self.parameter_kind(Some(ty), generics);
                let linear = kind.is_some() && !self.parameter_copy(Some(ty), generics);
                Facts {
                    kind,
                    linear,
                    ..Facts::default()
                }
            }
            Type::Tuple(elements) => Facts::aggregate(
                elements
                    .iter()
                    .enumerate()
                    .map(|(i, elem)| {
                        (
                            i.to_string(),
                            self.facts_from_type(elem, generics, module, depth + 1),
                        )
                    })
                    .collect(),
            ),
            Type::Named { name, arguments } => {
                let canonical = self
                    .declarations
                    .resolve_type_path(name, module)
                    .unwrap_or_else(|| name.clone());
                let Some(decl) = self.registry.types.get(&canonical) else {
                    return Facts::default();
                };
                if decl.fields.is_empty() {
                    return Facts::default();
                }
                let mut subst = decl
                    .generics
                    .iter()
                    .zip(arguments)
                    .map(|(p, arg)| (p.name.clone(), arg.clone()))
                    .collect::<HashMap<_, _>>();
                let _ = crate::semantic::infer_callable_generics(
                    &decl.generics,
                    &mut subst,
                    |bound, known| {
                        self.declarations
                            .resolve(&bound.substitute(known), &decl.module)
                    },
                );
                let mut fields = HashMap::new();
                for (field_name, field_template) in &decl.fields {
                    let instantiated = self
                        .declarations
                        .resolve(field_template, &decl.module)
                        .substitute(&subst);
                    let mut field_facts =
                        self.facts_from_type(&instantiated, generics, module, depth + 1);
                    if let Some(declared_kind) = self.declared_param_callable_kind(
                        field_template,
                        &decl.generics,
                        &decl.module,
                    ) {
                        field_facts.kind = Some(
                            field_facts
                                .kind
                                .map_or(declared_kind, |existing| existing.max(declared_kind)),
                        );
                        if field_facts.kind == Some(CallableKind::Once) {
                            field_facts.linear = true;
                        }
                    }
                    fields.insert(field_name.clone(), field_facts);
                }
                Facts::aggregate(fields)
            }
            _ => Facts::default(),
        }
    }
    pub(super) fn declared_param_callable_kind(
        &self,
        ty: &Type,
        generics: &[GenericParameter],
        module: &[String],
    ) -> Option<CallableKind> {
        let (Type::Variable(name) | Type::BoundVariable { name, .. }) = ty else {
            return None;
        };
        generics
            .iter()
            .find(|parameter| parameter.name == *name)?
            .bounds
            .iter()
            .filter_map(|bound| {
                let resolved = self.declarations.resolve(bound, module);
                let Type::Named { name, .. } = resolved else {
                    return None;
                };
                (!self.declarations.is_declared_type(&name))
                    .then(|| rils_builtins::callable_trait_kind(&name))
                    .flatten()
            })
            .max()
    }
    fn parameter_kind(
        &self,
        ty: Option<&Type>,
        generics: &[GenericParameter],
    ) -> Option<CallableKind> {
        let ty = ty?;
        let bounds = match ty {
            Type::Variable(name) => generics
                .iter()
                .find(|parameter| parameter.name == *name)?
                .bounds
                .as_slice(),
            Type::BoundVariable { bounds, .. } => bounds,
            Type::Function { .. } => return None,
            _ => return None,
        };
        bounds
            .iter()
            .filter_map(|bound| self.bound_kind(bound))
            .max()
    }
    fn parameter_copy(&self, ty: Option<&Type>, generics: &[GenericParameter]) -> bool {
        let Some(Type::Variable(name) | Type::BoundVariable { name, .. }) = ty else {
            return false;
        };
        generics
            .iter()
            .find(|parameter| parameter.name == *name)
            .is_some_and(|parameter| {
                parameter.bounds.iter().any(|bound| {
                    self.declarations.resolve(bound, &self.module)
                        == Type::named("core::clone::Copy")
                })
            })
    }
    pub(super) fn statements(&mut self, statements: &[Stmt], state: &mut State) -> Facts {
        let mut result = Facts::default();
        for statement in statements {
            if state.unreachable {
                break;
            }
            result = Facts::default();
            match statement {
                Stmt::Function {
                    body,
                    name_span,
                    attributes,
                    ..
                } => {
                    if crate::ast::has_compiler_internal_attribute(attributes) {
                        continue;
                    }
                    if let Some(id) = self.definitions.resolution(*name_span) {
                        self.bind(id, self.function_value(body.span), state);
                    }
                    if let Some(function) = self.registry.functions.get(&body.span).cloned() {
                        self.function(&function, state);
                    }
                }
                Stmt::Impl { methods, .. } => {
                    for method in methods {
                        if let Some(function) =
                            self.registry.functions.get(&method.body.span).cloned()
                        {
                            self.function(&function, state);
                        }
                    }
                }
                Stmt::Let {
                    pattern,
                    type_annotation,
                    initializer,
                    else_branch,
                    span,
                    ..
                } => {
                    let scrutinee_ty = self.ty(initializer);
                    let facts = self.expression(initializer, Access::Owned, state);
                    if let Some(annotation) = type_annotation {
                        self.check_type_annotation_contracts(
                            annotation,
                            &scrutinee_ty,
                            &facts,
                            *span,
                        );
                    }
                    if let Some(else_branch) = else_branch {
                        let mut else_state = state.clone();
                        self.statements(&else_branch.statements, &mut else_state);
                    }
                    self.pattern(
                        self.types
                            .resolved_pattern(&self.registry.patterns, pattern),
                        &facts,
                        &scrutinee_ty,
                        state,
                    );
                }
                Stmt::Expr {
                    expression,
                    terminated,
                } => {
                    let value = self.expression(expression, Access::Owned, state);
                    if !terminated {
                        result = value;
                    }
                }
                Stmt::Return { value, .. } => {
                    let facts = value
                        .as_ref()
                        .map(|value| self.expression(value, Access::Owned, state))
                        .unwrap_or_default();
                    self.returns.push(facts);
                    state.unreachable = true;
                }
                Stmt::Module {
                    name,
                    statements: Some(children),
                    ..
                } => {
                    self.module.push(name.clone());
                    self.statements(children, state);
                    self.module.pop();
                }
                Stmt::While {
                    condition, body, ..
                } => self.loop_body(Some(condition), None, None, body, state),
                Stmt::WhileLet {
                    pattern,
                    value,
                    body,
                    ..
                } => self.loop_body(Some(value), Some(pattern), None, body, state),
                Stmt::For {
                    pattern,
                    iterable,
                    body,
                    ..
                } => self.loop_body(None, Some(pattern), Some(iterable), body, state),
                Stmt::Loop { body, .. } => self.loop_body(None, None, None, body, state),
                Stmt::Break { value, .. } => {
                    if let Some(value) = value {
                        self.expression(value, Access::Owned, state);
                    }
                    if let Some((breaks, _)) = self.loops.last_mut() {
                        breaks.push(state.clone());
                    }
                    state.unreachable = true;
                }
                Stmt::Continue { .. } => {
                    if let Some((_, continues)) = self.loops.last_mut() {
                        continues.push(state.clone());
                    }
                    state.unreachable = true;
                }
                _ => {}
            }
        }
        result
    }
    fn loop_body(
        &mut self,
        condition: Option<&Expr>,
        pattern: Option<&crate::ast::Pattern>,
        iterable: Option<&Expr>,
        body: &Block,
        state: &mut State,
    ) {
        if let Some(iterable) = iterable {
            self.expression(iterable, Access::Owned, state);
        }
        let before = state.clone();
        let (cond_facts, cond_ty) = if let Some(condition) = condition {
            let ty = self.ty(condition);
            (self.expression(condition, Access::Owned, state), ty)
        } else {
            (Facts::default(), Type::Unknown)
        };
        let after_condition = state.clone();
        if let Some(pattern) = pattern {
            self.pattern(
                self.types
                    .resolved_pattern(&self.registry.patterns, pattern),
                &cond_facts,
                &cond_ty,
                state,
            );
        }
        self.loops.push((Vec::new(), Vec::new()));
        self.statements(&body.statements, state);
        let (mut breaks, mut backedges) = self.loops.pop().unwrap();
        if !state.unreachable {
            backedges.push(state.clone());
        }
        for edge in &backedges {
            for (id, span) in &edge.consumed {
                if !before.consumed.contains_key(id) && before.bindings.contains_key(&id.root) {
                    self.diagnostic(
                        "FnOnce callable may be consumed more than once by a loop",
                        *span,
                    );
                }
            }
        }
        if condition.is_some() || iterable.is_some() {
            breaks.push(after_condition);
            breaks.extend(backedges);
        }
        *state = State::merge(&breaks);
    }
}
