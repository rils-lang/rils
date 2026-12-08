//! Lower storage paths and projections of computed values.
use super::*;

impl<'a> FunctionLowerer<'a> {
    fn root_local_with_deref(&mut self, root: &Expr) -> Option<(LocalId, bool)> {
        match root {
            Expr::Variable { name, span } => match self.lookup_binding(name) {
                Some(ScopedBinding::Local(local)) => Some((local, false)),
                Some(ScopedBinding::GuardRef(local)) => Some((local, true)),
                Some(ScopedBinding::DirectFunction(_) | ScopedBinding::GenericTemplate(_)) => None,
                None => self.module_local(*span).map(|local| (local, false)),
            },
            Expr::Path { segments, span } => {
                let name = segments.last()?;
                self.module_local(Span::in_source(
                    span.source,
                    span.end - name.len(),
                    span.end,
                ))
                .map(|local| (local, false))
            }
            _ => None,
        }
    }

    pub(super) fn is_local_place_root(&mut self, expression: &Expr) -> bool {
        let mut current = expression;
        loop {
            match current {
                Expr::Member { object, .. } | Expr::Index { object, .. } => current = object,
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => current = operand,
                _ => return self.root_local_with_deref(current).is_some(),
            }
        }
    }

    fn projection_root(
        &mut self,
        expression: &'a Expr,
        projections: &mut Vec<HirProjection>,
    ) -> Result<&'a Expr, CompileError> {
        let (root, projection) = match expression {
            Expr::Member {
                object, name, span, ..
            } => {
                let root = self.projection_root(object, projections)?;
                let field = match name.parse::<usize>() {
                    Ok(index) => HirProjection::TupleField(index),
                    Err(_) => self.record_field_projection(expression, object, name, *span)?,
                };
                (root, field)
            }
            Expr::Index { object, index, .. } => {
                let root = self.projection_root(object, projections)?;
                (
                    root,
                    HirProjection::Index(Box::new(self.expression(index)?)),
                )
            }
            Expr::Unary {
                operator: UnaryOp::Dereference,
                operand,
                ..
            } => {
                let root = self.projection_root(operand, projections)?;
                (root, HirProjection::Deref)
            }
            _ => return Ok(expression),
        };
        projections.push(projection);
        Ok(root)
    }

    pub(super) fn place(&mut self, expression: &'a Expr) -> Result<HirPlace, CompileError> {
        let mut projections = Vec::new();
        let root = self.projection_root(expression, &mut projections)?;
        let (local, needs_deref) = self.root_local_with_deref(root).ok_or_else(|| match root {
            Expr::Path { .. } => CompileError::new("expected a static place", root.span()),
            Expr::Variable { name, .. } => {
                CompileError::unsupported(format!("unknown local `{name}`"), root.span())
            }
            _ => CompileError::unsupported("place must be rooted in a local value", root.span()),
        })?;
        if needs_deref {
            projections.insert(0, HirProjection::Deref);
        }
        Ok(HirPlace { local, projections })
    }

    /// An implicit receiver borrow can project through an existing reference or
    /// own the temporary receiver for the call. Explicit borrows use `place`.
    pub(super) fn projected_operand(
        &mut self,
        expression: &'a Expr,
        borrow: Option<bool>,
    ) -> Result<HirExpression, CompileError> {
        let span = expression.span();
        let mut projections = Vec::new();
        let root = self.projection_root(expression, &mut projections)?;
        if let Some((local, needs_deref)) = self.root_local_with_deref(root) {
            if needs_deref {
                projections.insert(0, HirProjection::Deref);
            }
            let place = HirPlace { local, projections };
            return Ok(match borrow {
                Some(mutable) => HirExpression::BorrowPlace {
                    place,
                    mutable,
                    span,
                },
                None => HirExpression::Place { place, span },
            });
        }
        let mut owner = self.expression(root)?;
        if let Some(mutable) = borrow
            && !matches!(self.expression_type(root), Some(Type::Reference { .. }))
        {
            owner = HirExpression::BorrowTemporary {
                value: Box::new(owner),
                mutable,
                span: root.span(),
            };
        }
        Ok(HirExpression::ProjectTemporary {
            owner: Box::new(owner),
            projections,
            borrow,
            span,
        })
    }

    pub(super) fn nominal_type_id(
        &self,
        owner: &rils_frontend::semantic::NominalOwner,
        span: Span,
    ) -> Result<TypeId, CompileError> {
        use rils_frontend::semantic::NominalOwner;
        match owner {
            NominalOwner::Source { declaration, .. } => self.types.declarations.get(declaration),
            NominalOwner::Builtin(name) => self.types.names.get(*name),
            NominalOwner::Host(name) => self.types.names.get(name.as_ref()),
        }
        .copied()
        .ok_or_else(|| {
            CompileError::new(
                format!("missing bytecode declaration for type `{}`", owner.name()),
                span,
            )
        })
    }

    pub(super) fn record_field_projection(
        &self,
        expression: &Expr,
        object: &Expr,
        name: &str,
        span: Span,
    ) -> Result<HirProjection, CompileError> {
        if let Some(field) = self
            .typeck_results
            .resolved_field(self.expression_id(expression)?)
        {
            let type_id = self.nominal_type_id(&field.owner, span)?;
            return Ok(HirProjection::RecordField {
                type_id,
                index: field.index,
            });
        }
        let ty = self.expression_type(object).ok_or_else(|| {
            CompileError::unsupported("field receiver has no resolved type", span)
        })?;
        let ty = self.declaration_types.peel_deref_for_field(&ty, name);
        if matches!(ty, Type::Variable(_) | Type::BoundVariable { .. }) {
            // The frontend checked the member, but this receiver has no concrete
            // record declaration in this body.
            let field_type = self.expression_type(expression).unwrap_or(Type::Unit);
            return Ok(HirProjection::Field {
                name: name.to_owned(),
                field_type,
            });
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
        if !self.types.names.contains_key(&type_name) {
            // External records without a module type entry bind to their live layout.
            let field_type = self.expression_type(expression).unwrap_or(Type::Unit);
            return Ok(HirProjection::Field {
                name: name.to_owned(),
                field_type,
            });
        }
        Err(CompileError::new(
            format!("no resolved field `{name}` on `{type_name}`"),
            span,
        ))
    }
}
