//! Lower storage paths and projections of computed values.
use super::*;

impl FunctionLowerer<'_> {
    fn root_local(&mut self, root: &Expr) -> Option<LocalId> {
        match root {
            Expr::Variable { name, span } => self.value_local(name, *span),
            Expr::Path { segments, span } => {
                let name = segments.last()?;
                self.module_local(Span::in_source(
                    span.source,
                    span.end - name.len(),
                    span.end,
                ))
            }
            _ => None,
        }
    }

    fn projection_root<'e>(
        &mut self,
        expression: &'e Expr,
        projections: &mut Vec<HirProjection>,
    ) -> Result<&'e Expr, CompileError> {
        let (root, projection) = match expression {
            Expr::Member { object, name, span } => {
                let root = self.projection_root(object, projections)?;
                let field = match name.parse::<usize>() {
                    Ok(index) => HirProjection::Index(Box::new(HirExpression::Literal {
                        value: HirLiteral::Usize(index),
                        span: *span,
                    })),
                    Err(_) => self.record_field_projection(object, name, *span)?,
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
            } => return self.projection_root(operand, projections),
            _ => return Ok(expression),
        };
        projections.push(projection);
        Ok(root)
    }

    pub(super) fn place(&mut self, expression: &Expr) -> Result<HirPlace, CompileError> {
        let mut projections = Vec::new();
        let root = self.projection_root(expression, &mut projections)?;
        let local = self.root_local(root).ok_or_else(|| match root {
            Expr::Path { .. } => CompileError::new("expected a static place", root.span()),
            Expr::Variable { name, .. } => {
                CompileError::unsupported(format!("unknown local `{name}`"), root.span())
            }
            _ => CompileError::unsupported("place must be rooted in a local value", root.span()),
        })?;
        Ok(HirPlace { local, projections })
    }

    /// An implicit receiver borrow can project through an existing reference or
    /// own the temporary receiver for the call. Explicit borrows use `place`.
    pub(super) fn projected_operand(
        &mut self,
        expression: &Expr,
        borrow: Option<bool>,
    ) -> Result<HirExpression, CompileError> {
        let span = expression.span();
        let mut projections = Vec::new();
        let root = self.projection_root(expression, &mut projections)?;
        if let Some(local) = self.root_local(root) {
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
}
