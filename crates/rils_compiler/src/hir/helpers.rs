use super::*;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn borrowed_operand(
        &mut self,
        expression: &'a Expr,
    ) -> Result<HirExpression, CompileError> {
        fn is_place(lowerer: &FunctionLowerer, expression: &Expr) -> bool {
            match expression {
                Expr::Variable { name, .. } => name != "None",
                Expr::Path { segments, span } => lowerer.data_path_local(segments, *span),
                Expr::Member { object, .. } | Expr::Index { object, .. } => {
                    is_place(lowerer, object)
                }
                _ => false,
            }
        }
        if let Expr::Unary {
            operator: UnaryOp::Dereference,
            operand,
            ..
        } = expression
        {
            if self.is_local_place_root(expression) {
                return Ok(HirExpression::BorrowPlace {
                    place: self.place(expression)?,
                    mutable: false,
                    span: expression.span(),
                });
            }
            return Ok(HirExpression::Reborrow {
                reference: Box::new(self.expression(operand)?),
                mutable: false,
                span: expression.span(),
            });
        }
        if is_place(self, expression) {
            self.method_receiver(expression, ReceiverMode::Reference { mutable: false })
        } else {
            self.expression(expression)
        }
    }

    pub(super) fn should_drop_local_on_scope_exit(&self, local: LocalId) -> bool {
        !self.captured.contains(&local)
            && !self
                .module_locals
                .values()
                .any(|&slot_local| slot_local == local)
    }

    pub(super) fn block_statements(
        &mut self,
        block: &'a Block,
    ) -> Result<Vec<HirStatement>, CompileError> {
        let first_local = self.mutable.len();
        self.scopes.push(HashMap::new());
        let mut statements = self.statements(&block.statements)?;
        self.scopes.pop();
        for local in (first_local..self.mutable.len()).rev() {
            if !self.should_drop_local_on_scope_exit(local) {
                continue;
            }
            statements.push(HirStatement::DropLocal {
                local,
                scope_exit: true,
                span: block.span,
            });
        }
        Ok(statements)
    }

    pub(super) fn pattern(
        &mut self,
        pattern: &rils_frontend::semantic::ResolvedPattern,
        expected: &Type,
        borrowed: Option<bool>,
        guard_ref_mode: bool,
        arm_locals: &mut HashMap<String, LocalId>,
        span: Span,
    ) -> Result<HirPattern, CompileError> {
        use rils_frontend::semantic::ResolvedPattern;
        if let Type::Reference { mutable, inner } = expected
            && matches!(
                pattern,
                ResolvedPattern::Tuple { .. }
                    | ResolvedPattern::Array { .. }
                    | ResolvedPattern::Variant { .. }
                    | ResolvedPattern::Record { .. }
                    | ResolvedPattern::Literal(_)
            )
        {
            return self.pattern(
                pattern,
                inner,
                Some(*mutable && borrowed.unwrap_or(true)),
                guard_ref_mode,
                arm_locals,
                span,
            );
        }
        let bind_local = |this: &mut Self,
                          arm_locals: &mut HashMap<String, LocalId>,
                          binding: &rils_frontend::semantic::ResolvedBinding,
                          expected: &Type,
                          borrowed: Option<bool>|
         -> LocalId {
            if let Some(&existing) = arm_locals.get(&binding.name) {
                return existing;
            }
            let local = this.mutable.len();
            this.mutable.push(!guard_ref_mode && binding.mutable);
            let binding_type = match borrowed {
                Some(mutable) => Type::Reference {
                    mutable,
                    inner: Box::new(expected.clone()),
                },
                None => expected.clone(),
            };
            this.local_types.push(binding_type);
            let scoped = if guard_ref_mode {
                ScopedBinding::GuardRef(local)
            } else {
                ScopedBinding::Local(local)
            };
            this.scopes
                .last_mut()
                .unwrap()
                .insert(binding.name.clone(), scoped);
            arm_locals.insert(binding.name.clone(), local);
            local
        };
        Ok(match pattern {
            ResolvedPattern::Wildcard => HirPattern::Wildcard,
            ResolvedPattern::Binding(binding) => {
                HirPattern::Binding(bind_local(self, arm_locals, binding, expected, borrowed))
            }
            ResolvedPattern::At { binding, pattern } => {
                let local = bind_local(self, arm_locals, binding, expected, borrowed);
                let inner = self.pattern(
                    pattern,
                    expected,
                    borrowed,
                    guard_ref_mode,
                    arm_locals,
                    span,
                )?;
                HirPattern::At {
                    binding: local,
                    pattern: Box::new(inner),
                }
            }
            ResolvedPattern::Or(alternatives) => {
                let lowered = alternatives
                    .iter()
                    .map(|alt| {
                        self.pattern(alt, expected, borrowed, guard_ref_mode, arm_locals, span)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                HirPattern::Or(lowered)
            }
            ResolvedPattern::Literal(value) => {
                HirPattern::Literal(HirLiteral::from_literal(value).ok_or_else(|| {
                    CompileError::new("numeric pattern has no resolved type", span)
                })?)
            }
            ResolvedPattern::Tuple {
                prefix,
                suffix,
                has_rest,
            } => {
                let Type::Tuple(types) = expected else {
                    return Err(CompileError::new(
                        format!("tuple pattern cannot match value of type `{expected}`"),
                        span,
                    ));
                };
                let ok = if *has_rest {
                    prefix.len() + suffix.len() <= types.len()
                } else {
                    prefix.len() == types.len()
                };
                if !ok {
                    return Err(CompileError::new(
                        format!(
                            "tuple pattern has {} elements, expected {}",
                            prefix.len() + suffix.len(),
                            types.len()
                        ),
                        span,
                    ));
                }
                let lowered_prefix = prefix
                    .iter()
                    .zip(types)
                    .map(|(child, ty)| {
                        self.pattern(child, ty, borrowed, guard_ref_mode, arm_locals, span)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let suffix_start = types.len() - suffix.len();
                let lowered_suffix = suffix
                    .iter()
                    .zip(&types[suffix_start..])
                    .map(|(child, ty)| {
                        self.pattern(child, ty, borrowed, guard_ref_mode, arm_locals, span)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                HirPattern::Tuple {
                    prefix: lowered_prefix,
                    suffix: lowered_suffix,
                    has_rest: *has_rest,
                }
            }
            ResolvedPattern::Array {
                prefix,
                suffix,
                has_rest,
            } => {
                let Type::Array { element, length } = expected else {
                    return Err(CompileError::new(
                        format!("array pattern cannot match value of type `{expected}`"),
                        span,
                    ));
                };
                let ok = if *has_rest {
                    prefix.len() + suffix.len() <= *length
                } else {
                    prefix.len() == *length
                };
                if !ok {
                    return Err(CompileError::new(
                        format!(
                            "array pattern has {} elements, expected {}",
                            prefix.len() + suffix.len(),
                            length
                        ),
                        span,
                    ));
                }
                let lowered_prefix = prefix
                    .iter()
                    .map(|child| {
                        self.pattern(child, element, borrowed, guard_ref_mode, arm_locals, span)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let lowered_suffix = suffix
                    .iter()
                    .map(|child| {
                        self.pattern(child, element, borrowed, guard_ref_mode, arm_locals, span)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                HirPattern::Array {
                    prefix: lowered_prefix,
                    suffix: lowered_suffix,
                    has_rest: *has_rest,
                }
            }
            ResolvedPattern::Variant { id, fields } => {
                let owner = self.nominal_type_id(&id.owner, span)?;
                let fields = fields
                    .as_ref()
                    .map(|f| {
                        f.iter()
                            .enumerate()
                            .map(|(field_index, p)| {
                                let field_ty = self.pattern_field_type(
                                    owner,
                                    Some(id.index),
                                    id.native,
                                    field_index,
                                    expected,
                                );
                                self.pattern(
                                    p,
                                    &field_ty,
                                    borrowed,
                                    guard_ref_mode,
                                    arm_locals,
                                    span,
                                )
                            })
                            .collect::<Result<_, _>>()
                    })
                    .transpose()?;
                HirPattern::Variant {
                    id: rils_frontend::semantic::VariantId {
                        owner,
                        index: id.index,
                        native: id.native,
                    },
                    fields,
                }
            }
            ResolvedPattern::Record {
                owner,
                variant,
                fields,
            } => {
                let owner_id = self.nominal_type_id(owner, span)?;
                let fields = fields
                    .iter()
                    .map(|(index, p)| {
                        let field_ty =
                            self.pattern_field_type(owner_id, *variant, None, *index, expected);
                        Ok((
                            *index,
                            self.pattern(p, &field_ty, borrowed, guard_ref_mode, arm_locals, span)?,
                        ))
                    })
                    .collect::<Result<_, CompileError>>()?;
                HirPattern::Record {
                    owner: owner_id,
                    variant: *variant,
                    fields,
                }
            }
        })
    }

    pub(super) fn record_pattern_def_spans(&mut self, pattern: &crate::ast::Pattern) {
        match pattern {
            crate::ast::Pattern::Binding { name, span, .. } => {
                if let Some(ScopedBinding::Local(local)) =
                    self.scopes.last().and_then(|scope| scope.get(name))
                {
                    self.local_by_def_span.insert(*span, *local);
                }
            }
            crate::ast::Pattern::At {
                name,
                name_span,
                pattern,
                ..
            } => {
                if let Some(ScopedBinding::Local(local)) =
                    self.scopes.last().and_then(|scope| scope.get(name))
                {
                    self.local_by_def_span.insert(*name_span, *local);
                }
                self.record_pattern_def_spans(pattern);
            }
            crate::ast::Pattern::Or { patterns, .. } => {
                for alt in patterns {
                    self.record_pattern_def_spans(alt);
                }
            }
            crate::ast::Pattern::Tuple { elements, .. }
            | crate::ast::Pattern::Array { elements, .. } => {
                for element in elements {
                    self.record_pattern_def_spans(element);
                }
            }
            crate::ast::Pattern::TupleVariant { fields, .. } => {
                for field in fields {
                    self.record_pattern_def_spans(field);
                }
            }
            crate::ast::Pattern::Record { fields, .. } => {
                for (_, field) in fields {
                    self.record_pattern_def_spans(field);
                }
            }
            crate::ast::Pattern::Wildcard { .. }
            | crate::ast::Pattern::Rest { .. }
            | crate::ast::Pattern::Literal { .. }
            | crate::ast::Pattern::Path { .. } => {}
        }
    }

    pub(super) fn collect_pattern_definitions(
        &self,
        pattern: &crate::ast::Pattern,
        seen: &mut HashSet<LocalId>,
        out: &mut Vec<(LocalId, rils_frontend::DefId)>,
    ) {
        match pattern {
            crate::ast::Pattern::Binding { name, span, .. } => {
                if let Some(ScopedBinding::Local(local)) =
                    self.scopes.last().and_then(|scope| scope.get(name))
                    && seen.insert(*local)
                    && let Some(def_id) = self.def_map.resolution(*span)
                {
                    out.push((*local, def_id));
                }
            }
            crate::ast::Pattern::At {
                name,
                name_span,
                pattern,
                ..
            } => {
                if let Some(ScopedBinding::Local(local)) =
                    self.scopes.last().and_then(|scope| scope.get(name))
                    && seen.insert(*local)
                    && let Some(def_id) = self.def_map.resolution(*name_span)
                {
                    out.push((*local, def_id));
                }
                self.collect_pattern_definitions(pattern, seen, out);
            }
            crate::ast::Pattern::Or { patterns, .. } => {
                for alt in patterns {
                    self.collect_pattern_definitions(alt, seen, out);
                }
            }
            crate::ast::Pattern::Tuple { elements, .. }
            | crate::ast::Pattern::Array { elements, .. } => {
                for element in elements {
                    self.collect_pattern_definitions(element, seen, out);
                }
            }
            crate::ast::Pattern::TupleVariant { fields, .. } => {
                for field in fields {
                    self.collect_pattern_definitions(field, seen, out);
                }
            }
            crate::ast::Pattern::Record { fields, .. } => {
                for (_, field) in fields {
                    self.collect_pattern_definitions(field, seen, out);
                }
            }
            crate::ast::Pattern::Wildcard { .. }
            | crate::ast::Pattern::Rest { .. }
            | crate::ast::Pattern::Literal { .. }
            | crate::ast::Pattern::Path { .. } => {}
        }
    }

    pub(super) fn pattern_field_type(
        &self,
        type_id: TypeId,
        variant: Option<usize>,
        native: Option<rils_builtins::SumBranch>,
        field_index: usize,
        owner_type: &Type,
    ) -> Type {
        instantiate_nominal_field_type(
            self.type_definitions,
            type_id,
            variant,
            native,
            field_index,
            owner_type,
        )
    }

    pub(super) fn resolve_iterator_type(&self, iterable_type: &Type) -> Type {
        if !matches!(iterable_type, Type::Reference { .. })
            && let Some(Type::Function { return_type, .. }) =
                rils_frontend::standard_library::builtin_trait_member_type(
                    "IntoIterator",
                    iterable_type,
                    "into_iter",
                )
            && return_type.is_concrete_type()
        {
            return self.resolved_signature_type(&return_type);
        }
        let projected = self.declaration_types.resolve_canonical(&Type::Associated {
            base: Box::new(iterable_type.clone()),
            trait_name: Some("core::iter::IntoIterator".into()),
            trait_arguments: Vec::new(),
            name: "IntoIter".into(),
            arguments: Vec::new(),
        });
        if projected.is_concrete_type() {
            return projected;
        }
        iterable_type.clone()
    }

    pub(super) fn resolve_iterable_item_type(&self, iterable_type: &Type) -> Option<Type> {
        let iterator_type = self.resolve_iterator_type(iterable_type);
        if let Some(Type::Function { return_type, .. }) =
            rils_frontend::standard_library::builtin_trait_member_type(
                "Iterator",
                &iterator_type,
                "next",
            )
            && let Type::Option(item) = *return_type
            && item.is_concrete_type()
        {
            return Some(self.resolved_signature_type(&item));
        }
        let projected = self.declaration_types.resolve_canonical(&Type::Associated {
            base: Box::new(iterable_type.clone()),
            trait_name: Some("core::iter::IntoIterator".into()),
            trait_arguments: Vec::new(),
            name: "Item".into(),
            arguments: Vec::new(),
        });
        projected.is_concrete_type().then_some(projected)
    }

    pub(super) fn resolve_native_return_type(
        &self,
        symbol: &str,
        expression: Option<&Expr>,
    ) -> Type {
        if let Some(expression) = expression
            && let Some(ty) = self
                .expression_type(expression)
                .map(|ty| self.resolved_signature_type(&ty))
            && ty.is_concrete_type()
        {
            return ty;
        }
        if let Some(signature) = rils_builtins::native_member(symbol)
            .and_then(rils_frontend::standard_library::erased_builtin_member_signature)
            .or_else(|| rils_frontend::standard_library::erased_intrinsic_symbol_signature(symbol))
            .or_else(|| {
                rils_builtins::native_function(symbol).and_then(|function| {
                    rils_frontend::standard_library::erased_standard_function_signature(
                        function.path,
                    )
                })
            })
            && signature.return_type.is_concrete_type()
        {
            return signature.return_type;
        }
        Type::Unit
    }

    pub(super) fn dereference_layers(
        &mut self,
        expression: &'a Expr,
        count: usize,
    ) -> Result<HirExpression, CompileError> {
        let mut lowered = self.expression(expression)?;
        let mut current_type = self.expression_type(expression).unwrap_or(Type::Unit);
        let span = expression.span();
        for _ in 0..count {
            current_type = match current_type {
                Type::Reference {
                    mutable: outer_mut,
                    inner,
                } => match *inner {
                    Type::Reference {
                        mutable: inner_mut,
                        inner: leaf,
                    } => Type::Reference {
                        mutable: outer_mut && inner_mut,
                        inner: leaf,
                    },
                    other => other,
                },
                other => other,
            };
            lowered = HirExpression::Unary {
                operator: UnaryOp::Dereference,
                operand: Box::new(lowered),
                numeric: None,
                result_type: current_type.clone(),
                span,
            };
        }
        Ok(lowered)
    }

    pub(super) fn method_receiver_for_depth(
        &mut self,
        expression: &'a Expr,
        receiver: ReceiverMode,
        target_depth: usize,
    ) -> Result<HirExpression, CompileError> {
        let expr_depth = self
            .expression_type(expression)
            .as_ref()
            .map_or(0, reference_depth);
        match receiver {
            ReceiverMode::Owned => {
                let peel = expr_depth.saturating_sub(target_depth);
                if peel > 0 && self.is_local_place_root(expression) {
                    let mut place = self.place(expression)?;
                    for _ in 0..peel {
                        place.projections.push(HirProjection::Deref);
                    }
                    return Ok(HirExpression::Place {
                        place,
                        span: expression.span(),
                    });
                }
                self.dereference_layers(expression, peel)
            }
            ReceiverMode::Reference { mutable } if expr_depth > target_depth => {
                let peel = expr_depth - target_depth;
                let mut inner_ty = self.expression_type(expression);
                for _ in 0..peel {
                    inner_ty = match inner_ty {
                        Some(Type::Reference { inner, .. }) => Some(*inner),
                        other => other,
                    };
                }
                let unsized_target = matches!(inner_ty, Some(Type::Str | Type::Slice(_)));
                if !unsized_target && self.is_local_place_root(expression) {
                    let mut place = self.place(expression)?;
                    for _ in 0..peel {
                        place.projections.push(HirProjection::Deref);
                    }
                    return Ok(HirExpression::BorrowPlace {
                        place,
                        mutable,
                        span: expression.span(),
                    });
                }
                let reference = self.dereference_layers(expression, peel - 1)?;
                Ok(HirExpression::Reborrow {
                    reference: Box::new(reference),
                    mutable,
                    span: expression.span(),
                })
            }
            ReceiverMode::Reference { mutable } => self.borrow_method_value(expression, mutable),
        }
    }

    pub(super) fn method_receiver(
        &mut self,
        expression: &'a Expr,
        receiver: ReceiverMode,
    ) -> Result<HirExpression, CompileError> {
        match receiver {
            ReceiverMode::Owned => self.expression(expression),
            ReceiverMode::Reference { .. } => {
                self.method_receiver_for_depth(expression, receiver, 0)
            }
        }
    }

    pub(super) fn source_method_receiver(
        &mut self,
        expression: &'a Expr,
        member: &str,
        receiver: ReceiverMode,
    ) -> Result<HirExpression, CompileError> {
        if let Some(lowered) = self.lower_deref_method_receiver(expression, member, receiver)? {
            return Ok(lowered);
        }
        let target_depth = self.expression_type(expression).as_ref().map_or(0, |ty| {
            reference_depth(self.declaration_types.member_target(ty, member))
        });
        self.method_receiver_for_depth(expression, receiver, target_depth)
    }

    pub(super) fn slice_index_receiver(
        &mut self,
        object: &'a Expr,
        mutable: bool,
    ) -> Result<HirExpression, CompileError> {
        let is_slice_backing = |ty: &Type| {
            matches!(
                ty,
                Type::Array { .. } | Type::ArrayParameter { .. } | Type::Slice(_)
            ) || rils_frontend::standard_library::builtin_owner_name(ty) == Some("Vec")
        };
        let needs_deref = self.contains_deref_trait(object)
            || self.expression_type(object).is_some_and(|ty| {
                let mut inner = &ty;
                while let Type::Reference { inner: next, .. } = inner {
                    inner = next;
                }
                !is_slice_backing(inner)
            });
        if needs_deref {
            let span = object.span();
            let (mut current_ref, mut current_ty) = self.lower_place_to_ref(object, mutable)?;
            let mut visited = std::collections::HashSet::new();
            for _ in 0..32 {
                if is_slice_backing(&current_ty) || !visited.insert(current_ty.to_string()) {
                    break;
                }
                match self.step_ref_deref(current_ref, &current_ty, mutable, span)? {
                    Ok((next_ref, next_ty)) => {
                        current_ref = next_ref;
                        current_ty = next_ty;
                    }
                    Err(unchanged) => {
                        current_ref = unchanged;
                        break;
                    }
                }
            }
            return Ok(current_ref);
        }
        self.method_receiver(object, ReceiverMode::Reference { mutable })
    }

    pub(super) fn method_receiver_for_member(
        &mut self,
        expression: &'a Expr,
        member: &str,
        receiver: ReceiverMode,
        target_depth: usize,
    ) -> Result<HirExpression, CompileError> {
        if let Some(lowered) = self.lower_deref_method_receiver(expression, member, receiver)? {
            return Ok(lowered);
        }
        self.method_receiver_for_depth(expression, receiver, target_depth)
    }

    fn borrow_method_value(
        &mut self,
        expression: &'a Expr,
        mutable: bool,
    ) -> Result<HirExpression, CompileError> {
        match expression {
            Expr::Path { segments, span } if self.data_path_local(segments, *span) => {
                Ok(HirExpression::BorrowLocal {
                    local: self.place(expression)?.local,
                    mutable,
                    span: *span,
                })
            }
            Expr::Variable { name, span } => {
                if let Some(local) = self.value_local(name, *span) {
                    Ok(HirExpression::BorrowLocal {
                        local,
                        mutable,
                        span: *span,
                    })
                } else {
                    Ok(HirExpression::BorrowTemporary {
                        value: Box::new(self.expression(expression)?),
                        mutable,
                        span: *span,
                    })
                }
            }
            Expr::Index {
                object,
                index,
                span,
            } if matches!(self.expression_type(expression), Some(Type::Slice(_))) => {
                let Some(Type::Slice(element)) = self.expression_type(expression) else {
                    unreachable!();
                };
                let receiver = self.slice_index_receiver(object, mutable)?;
                let range = self.expression(index)?;
                let symbol = if mutable {
                    "core::slice::slice::slice_mut"
                } else {
                    "core::slice::slice::slice"
                };
                Ok(HirExpression::CallNative {
                    symbol: symbol.to_owned(),
                    return_type: Type::Reference {
                        mutable,
                        inner: Box::new(Type::Slice(element)),
                    },
                    arguments: vec![receiver, range],
                    span: *span,
                })
            }
            Expr::Member { .. }
            | Expr::Index { .. }
            | Expr::Unary {
                operator: UnaryOp::Dereference,
                ..
            } => self.projected_operand(expression, Some(mutable)),
            _ => Ok(HirExpression::BorrowTemporary {
                value: Box::new(self.expression(expression)?),
                mutable,
                span: expression.span(),
            }),
        }
    }

    pub(super) fn lookup_binding(&self, name: &str) -> Option<ScopedBinding<'a>> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
    }

    pub(super) fn lookup(&self, name: &str) -> Option<LocalId> {
        match self.lookup_binding(name)? {
            ScopedBinding::Local(local) | ScopedBinding::GuardRef(local) => Some(local),
            ScopedBinding::DirectFunction(_) | ScopedBinding::GenericTemplate(_) => None,
        }
    }

    pub(super) fn type_id(&self, name: &str, span: Span) -> Result<TypeId, CompileError> {
        let resolved = self.signature_type(&Type::named(name));
        let name = match &resolved {
            Type::Named { name, .. } => name.as_str(),
            _ => name,
        };
        self.types.names.get(name).copied().ok_or_else(|| {
            CompileError::unsupported(format!("unknown bytecode type `{name}`"), span)
        })
    }

    pub(super) fn expression_id(
        &self,
        expression: &Expr,
    ) -> Result<rils_frontend::ExprId, CompileError> {
        self.expression_ids.get(expression).ok_or_else(|| {
            CompileError::new("expression has no semantic identity", expression.span())
        })
    }

    pub(super) fn pattern_id(
        &self,
        pattern: &crate::ast::Pattern,
    ) -> Result<rils_frontend::PatternId, CompileError> {
        self.pattern_ids
            .get(pattern)
            .ok_or_else(|| CompileError::new("pattern has no semantic identity", pattern.span()))
    }

    pub(super) fn expression_type(&self, expression: &Expr) -> Option<Type> {
        let id = self.expression_id(expression).ok()?;
        self.typeck_results
            .expression_type(id)
            .map(|ty| self.resolved_signature_type(ty))
    }

    pub(super) fn resolved_definition(&self, id: rils_frontend::ExprId) -> Option<MethodInfo> {
        let rils_frontend::semantic::ResolvedCall::Definition(definition) =
            self.typeck_results.resolved_call(id)?
        else {
            return None;
        };
        self.resolved_definitions.get(definition).copied()
    }

    pub(super) fn resolved_value(&self, id: rils_frontend::ExprId) -> Option<MethodInfo> {
        let definition = self.typeck_results.resolved_value(id)?;
        self.resolved_definitions.get(&definition).copied()
    }

    pub(super) fn resolved_import(
        &self,
        id: rils_frontend::ExprId,
    ) -> Option<(&str, &FunctionSignature, &str)> {
        let rils_frontend::semantic::ResolvedCall::Import {
            name,
            signature,
            capability,
        } = self.typeck_results.resolved_call(id)?
        else {
            return None;
        };
        Some((name, signature, capability))
    }

    pub(super) fn resolved_host(&self, id: rils_frontend::ExprId) -> Option<&str> {
        let rils_frontend::semantic::ResolvedCall::Host { path } =
            self.typeck_results.resolved_call(id)?
        else {
            return None;
        };
        Some(path)
    }

    pub(super) fn host_function(
        &self,
        name: &str,
        arguments: &[Expr],
        span: Span,
    ) -> Result<Option<HostFunctionDeclaration>, CompileError> {
        self.host_function_candidates(name)
            .map(|functions| self.select_host_overload(functions, arguments, None, span))
            .transpose()
    }

    pub(super) fn host_function_candidates(
        &self,
        name: &str,
    ) -> Option<&[HostFunctionDeclaration]> {
        let name = self.anchored_name(name);
        if !self.namespace.is_empty() {
            let relative = format!("{}::{name}", self.namespace);
            if let Some(functions) = self.host_functions.get(&relative) {
                return Some(functions);
            }
        }
        self.host_functions.get(&name).map(Vec::as_slice)
    }

    pub(super) fn host_method(
        &self,
        object: &Expr,
        name: &str,
        call_arguments: &[Expr],
        span: Span,
    ) -> Result<Option<HostFunctionDeclaration>, CompileError> {
        let object_type = self.expression_type_for_overload(object)?;
        let Type::Named {
            name: receiver_type,
            arguments: type_arguments,
        } = &object_type
        else {
            return Ok(None);
        };
        if !type_arguments.is_empty() {
            return Ok(None);
        }
        self.host_methods
            .get(&format!("{receiver_type}::{name}"))
            .map(|functions| {
                self.select_host_overload(functions, call_arguments, Some(object), span)
            })
            .transpose()
    }

    pub(super) fn select_host_overload(
        &self,
        candidates: &[HostFunctionDeclaration],
        arguments: &[Expr],
        receiver: Option<&Expr>,
        span: Span,
    ) -> Result<HostFunctionDeclaration, CompileError> {
        let actual_types = receiver
            .into_iter()
            .chain(arguments)
            .map(|argument| self.expression_type_for_overload(argument))
            .collect::<Result<Vec<_>, _>>()?;
        let mut matches = candidates
            .iter()
            .filter_map(|candidate| {
                let expected = candidate.signature.parameters.as_ref()?;
                (expected.len() == actual_types.len())
                    .then(|| overload_score(self.host_contract, expected, &actual_types))?
                    .map(|score| (score, candidate))
            })
            .collect::<Vec<_>>();
        matches.sort_by_key(|(score, candidate)| (*score, candidate.function_id));
        let name = candidates
            .first()
            .map(|candidate| candidate.name.as_str())
            .unwrap_or("<unknown>");
        let Some((best_score, best)) = matches.first().copied() else {
            return Err(CompileError::unsupported(
                format!(
                    "no host overload of `{name}` accepts ({})\navailable candidates:\n{}",
                    actual_types
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                    format_host_candidates(candidates)
                ),
                span,
            ));
        };
        if matches
            .get(1)
            .is_some_and(|(score, _)| *score == best_score)
        {
            return Err(CompileError::unsupported(
                format!(
                    "ambiguous host call `{name}` for arguments ({})\ncandidates:\n{}\nadd explicit type annotations or casts to select one overload",
                    actual_types
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                    format_host_candidates(
                        &matches
                            .iter()
                            .take_while(|(score, _)| *score == best_score)
                            .map(|(_, candidate)| (*candidate).clone())
                            .collect::<Vec<_>>()
                    )
                ),
                span,
            ));
        }
        Ok(best.clone())
    }

    pub(super) fn expression_type_for_overload(
        &self,
        expression: &Expr,
    ) -> Result<Type, CompileError> {
        if let Expr::Call {
            callee,
            arguments,
            span,
        } = expression
        {
            let direct_name = match callee.as_ref() {
                Expr::Path { segments, .. } => Some(self.resolve_self_path(segments).join("::")),
                Expr::Variable { name, .. } if self.lookup_binding(name).is_none() => {
                    Some(name.clone())
                }
                _ => None,
            };
            if let Some(name) = direct_name
                && let Some(candidates) = self.host_function_candidates(&name)
            {
                return self
                    .select_host_overload(candidates, arguments, None, *span)
                    .map(|function| function.signature.return_type);
            }
            if let Expr::Member { object, name, .. } = callee.as_ref() {
                let receiver_type = self.expression_type_for_overload(object)?;
                if let Type::Named {
                    name: receiver_type,
                    arguments: type_arguments,
                } = receiver_type
                    && type_arguments.is_empty()
                    && let Some(candidates) =
                        self.host_methods.get(&format!("{receiver_type}::{name}"))
                {
                    return self
                        .select_host_overload(candidates, arguments, Some(object), *span)
                        .map(|function| function.signature.return_type);
                }
            }
        }
        Ok(self.expression_type(expression).unwrap_or(Type::Unknown))
    }

    pub(super) fn symbol_id<T: Copy>(&self, symbols: &HashMap<String, T>, name: &str) -> Option<T> {
        let anchored = self.anchored_name(name);
        if anchored != name {
            return symbols.get(&anchored).copied();
        }
        if !self.namespace.is_empty() {
            let relative = format!("{}::{name}", self.namespace);
            if let Some(id) = symbols.get(&relative).copied() {
                return Some(id);
            }
        }
        symbols.get(name).copied()
    }

    pub(super) fn anchored_name(&self, name: &str) -> String {
        let path = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        let prefix = self
            .namespace
            .split("::")
            .filter(|segment| !segment.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let pkg_root = self.declaration_types.package_root(&prefix);
        resolve_anchored_path(&prefix, pkg_root, &path).unwrap_or_else(|| name.to_owned())
    }

    pub(super) fn resolve_self_path(&self, path: &[String]) -> Vec<String> {
        if path.first().is_some_and(|segment| segment == "Self")
            && let Some(Type::Named { name, .. }) = &self.self_type
        {
            return name
                .split("::")
                .map(str::to_owned)
                .chain(path.iter().skip(1).cloned())
                .collect();
        }
        path.to_vec()
    }

    pub(super) fn enum_variant_path(
        &self,
        path: &[String],
        span: Span,
    ) -> Result<(TypeId, String), CompileError> {
        let canonical = self.imported_variant_path(path);
        let path = canonical.as_deref().unwrap_or(path);
        if path.len() < 2 {
            return Err(CompileError::unsupported(
                "expected an enum variant path",
                span,
            ));
        }
        Ok((
            self.type_id(&path[..path.len() - 1].join("::"), span)?,
            path.last().unwrap().clone(),
        ))
    }

    pub(super) fn imported_variant_path(&self, path: &[String]) -> Option<Vec<String>> {
        let module = self
            .namespace
            .split("::")
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        self.declaration_types
            .variant_path(&path.join("::"), &module)
    }
}

pub(super) fn reference_depth(mut ty: &Type) -> usize {
    let mut depth = 0;
    while let Type::Reference { inner, .. } = ty {
        depth += 1;
        ty = inner;
    }
    depth
}
