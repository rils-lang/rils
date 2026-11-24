use super::*;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn borrowed_operand(
        &mut self,
        expression: &Expr,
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
    pub(super) fn block_statements(
        &mut self,
        block: &Block,
    ) -> Result<Vec<HirStatement>, CompileError> {
        let first_local = self.mutable.len();
        self.scopes.push(HashMap::new());
        let mut statements = self.statements(&block.statements)?;
        self.scopes.pop();
        for local in (first_local..self.mutable.len()).rev() {
            if self.captured.contains(&local) {
                continue;
            }
            statements.push(HirStatement::DropLocal {
                local,
                span: block.span,
            });
        }
        Ok(statements)
    }

    pub(super) fn pattern(&mut self, pattern: &Pattern) -> Result<HirPattern, CompileError> {
        Ok(match pattern {
            Pattern::Wildcard { .. } => HirPattern::Wildcard,
            Pattern::Binding { name, .. } => {
                if let Some(path) = self.imported_variant_path(std::slice::from_ref(name)) {
                    return Ok(HirPattern::Path(path));
                }
                let local = self.mutable.len();
                self.mutable.push(false);
                self.scopes.last_mut().unwrap().insert(name.clone(), local);
                HirPattern::Binding(local)
            }
            Pattern::Literal { value, span } => {
                HirPattern::Literal(HirLiteral::from_literal(value).ok_or_else(|| {
                    CompileError::new("numeric pattern has no resolved type", *span)
                })?)
            }
            Pattern::TupleVariant { path, fields, span } => HirPattern::TupleVariant {
                path: self.canonical_enum_variant_path(path, *span)?,
                fields: fields
                    .iter()
                    .map(|pattern| self.pattern(pattern))
                    .collect::<Result<_, _>>()?,
            },
            Pattern::Record { path, fields, span } => HirPattern::Record {
                path: self.canonical_record_pattern_path(path, *span)?,
                fields: fields
                    .iter()
                    .map(|(name, pattern)| Ok((name.clone(), self.pattern(pattern)?)))
                    .collect::<Result<_, CompileError>>()?,
            },
            Pattern::Path { path, span } => {
                HirPattern::Path(self.canonical_enum_variant_path(path, *span)?)
            }
        })
    }

    pub(super) fn place(&mut self, expression: &Expr) -> Result<HirPlace, CompileError> {
        match expression {
            Expr::Path { segments, span } => {
                let name = segments.last().unwrap();
                let member = Span::in_source(span.source, span.end - name.len(), span.end);
                let local = self
                    .module_local(member)
                    .ok_or_else(|| CompileError::new("expected a static place", *span))?;
                Ok(HirPlace {
                    local,
                    projections: Vec::new(),
                })
            }
            Expr::Variable { name, span } => Ok(HirPlace {
                local: self.value_local(name, *span).ok_or_else(|| {
                    CompileError::unsupported(format!("unknown local `{name}`"), *span)
                })?,
                projections: Vec::new(),
            }),
            Expr::Member { object, name, span } => {
                let mut place = self.place(object)?;
                place.projections.push(match name.parse::<usize>() {
                    Ok(index) => HirProjection::Index(Box::new(HirExpression::Literal {
                        value: HirLiteral::Usize(index),
                        span: *span,
                    })),
                    Err(_) => self.record_field_projection(object, name, *span)?,
                });
                Ok(place)
            }
            Expr::Index { object, index, .. } => {
                let mut place = self.place(object)?;
                place
                    .projections
                    .push(HirProjection::Index(Box::new(self.expression(index)?)));
                Ok(place)
            }
            Expr::Unary {
                operator: UnaryOp::Dereference,
                operand,
                ..
            } => self.place(operand),
            _ => Err(CompileError::unsupported(
                "place must be rooted in a local value",
                expression.span(),
            )),
        }
    }

    fn record_field_projection(
        &self,
        object: &Expr,
        name: &str,
        span: Span,
    ) -> Result<HirProjection, CompileError> {
        let mut ty = self.expression_type(object).ok_or_else(|| {
            CompileError::unsupported("field receiver has no resolved type", span)
        })?;
        while let Type::Reference { inner, .. } = &ty {
            ty = inner.as_ref().clone();
        }
        if matches!(
            ty,
            Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
        ) {
            // Existing generic paths can erase a receiver type after static
            // checking. Keep symbolic access until inference preserves it.
            return Ok(HirProjection::Field(name.to_owned()));
        }
        let Type::Named {
            name: type_name, ..
        } = ty
        else {
            return Err(CompileError::unsupported(
                format!("cannot resolve field `{name}` on {ty}"),
                span,
            ));
        };
        let Some(type_id) = self.types.get(&type_name).copied() else {
            // Host and standard-library records are not in this module's
            // type table; retain their symbolic field access.
            return Ok(HirProjection::Field(name.to_owned()));
        };
        let Some(HirTypeDefinition::Struct { fields, .. }) = self.type_definitions.get(type_id)
        else {
            return Err(CompileError::unsupported(
                format!("type `{type_name}` is not a record"),
                span,
            ));
        };
        let index = fields
            .iter()
            .position(|field| field.name == name)
            .ok_or_else(|| {
                CompileError::unsupported(
                    format!("struct `{type_name}` has no field `{name}`"),
                    span,
                )
            })?;
        Ok(HirProjection::RecordField { type_id, index })
    }

    pub(super) fn method_receiver(
        &mut self,
        expression: &Expr,
        receiver: ReceiverMode,
    ) -> Result<HirExpression, CompileError> {
        match receiver {
            ReceiverMode::Owned => self.expression(expression),
            ReceiverMode::Reference { mutable }
                if matches!(
                    self.expression_type(expression),
                    Some(Type::Reference { .. })
                ) =>
            {
                Ok(HirExpression::Reborrow {
                    reference: Box::new(self.expression(expression)?),
                    mutable,
                    span: expression.span(),
                })
            }
            ReceiverMode::Reference { mutable } => self.borrow_method_value(expression, mutable),
        }
    }

    pub(super) fn source_method_receiver(
        &mut self,
        expression: &Expr,
        member: &str,
        receiver: ReceiverMode,
    ) -> Result<HirExpression, CompileError> {
        if let ReceiverMode::Reference { mutable } = receiver
            && let Some(ty @ Type::Reference { .. }) = self.expression_type(expression)
            && self.declaration_types.member_target(&ty, member) == &ty
        {
            return self.borrow_method_value(expression, mutable);
        }
        self.method_receiver(expression, receiver)
    }

    fn borrow_method_value(
        &mut self,
        expression: &Expr,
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
            Expr::Variable { name, span } => Ok(HirExpression::BorrowLocal {
                local: self.value_local(name, *span).ok_or_else(|| {
                    CompileError::unsupported(format!("unknown local `{name}`"), *span)
                })?,
                mutable,
                span: *span,
            }),
            Expr::Member { .. } | Expr::Index { .. } => Ok(HirExpression::BorrowPlace {
                place: self.place(expression)?,
                mutable,
                span: expression.span(),
            }),
            _ => Ok(HirExpression::BorrowTemporary {
                value: Box::new(self.expression(expression)?),
                mutable,
                span: expression.span(),
            }),
        }
    }

    pub(super) fn lookup(&self, name: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    pub(super) fn type_id(&self, name: &str, span: Span) -> Result<TypeId, CompileError> {
        let resolved = self.signature_type(&Type::named(name));
        let name = match &resolved {
            Type::Named { name, .. } => name.as_str(),
            _ => name,
        };
        self.types.get(name).copied().ok_or_else(|| {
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
                Expr::Variable { name, .. } if self.lookup(name).is_none() => Some(name.clone()),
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
        resolve_anchored_path(&prefix, &path).unwrap_or_else(|| name.to_owned())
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

    pub(super) fn canonical_record_pattern_path(
        &self,
        path: &[String],
        span: Span,
    ) -> Result<Vec<String>, CompileError> {
        let name = path.join("::");
        if let Ok(type_id) = self.type_id(&name, span) {
            return Ok(self.canonical_type_path(type_id));
        }
        self.canonical_enum_variant_path(path, span)
    }

    pub(super) fn canonical_enum_variant_path(
        &self,
        path: &[String],
        span: Span,
    ) -> Result<Vec<String>, CompileError> {
        if let Some(path) = self.imported_variant_path(path) {
            return Ok(path);
        }
        let Some((variant, type_path)) = path.split_last() else {
            return Err(CompileError::unsupported(
                "expected an enum variant path",
                span,
            ));
        };
        let type_id = self.type_id(&type_path.join("::"), span)?;
        let mut canonical = self.canonical_type_path(type_id);
        canonical.push(variant.clone());
        Ok(canonical)
    }

    pub(super) fn canonical_type_path(&self, type_id: TypeId) -> Vec<String> {
        let name = match &self.type_definitions[type_id] {
            HirTypeDefinition::Struct { name, .. } | HirTypeDefinition::Enum { name, .. } => name,
        };
        name.split("::").map(str::to_owned).collect()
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
