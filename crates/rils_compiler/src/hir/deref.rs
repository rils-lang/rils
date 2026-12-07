//! Lower `core::ops::Deref` / `core::ops::DerefMut` dereferences, projections, and auto-deref
//! method receivers into explicit trait calls returning `&Target` / `&mut Target`.

use super::*;

impl<'a> FunctionLowerer<'a> {
    fn is_builtin_box(&self, ty: &Type) -> bool {
        matches!(
            ty,
            Type::Named { name, arguments }
                if matches!(name.as_str(), "Box" | "core::boxed::Box")
                    && arguments.len() == 1
                    && !self.declaration_types.is_declared_type(name)
        )
    }

    fn deref_target(&self, ty: &Type) -> Option<Type> {
        self.declaration_types.deref_target(ty)
    }

    /// Returns `true` if evaluating `expression` as a place (or deref chain) crosses at least one
    /// non-reference `Deref` / `DerefMut` trait boundary.
    pub(super) fn contains_deref_trait(&self, expression: &Expr) -> bool {
        let mut current = expression;
        loop {
            match current {
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => {
                    if let Some(ty) = self.expression_type(operand)
                        && !matches!(ty, Type::Reference { .. })
                        && self.deref_target(&ty).is_some()
                    {
                        return true;
                    }
                    current = operand;
                }
                Expr::Member { object, name, .. } => {
                    if let Some(ty) = self.expression_type(object) {
                        let mut peeled = ty;
                        while let Type::Reference { inner, .. } = peeled {
                            peeled = *inner;
                        }
                        if !self.declaration_types.has_direct_field(&peeled, name)
                            && self.deref_target(&peeled).is_some()
                        {
                            return true;
                        }
                    }
                    current = object;
                }
                Expr::Index { object, .. } => {
                    if let Some(ty) = self.expression_type(object) {
                        let mut peeled = ty;
                        while let Type::Reference { inner, .. } = peeled {
                            peeled = *inner;
                        }
                        if self.deref_target(&peeled).is_some() {
                            return true;
                        }
                    }
                    current = object;
                }
                _ => return false,
            }
        }
    }

    /// Emits `<receiver_ty as core::ops::Deref>::deref(&receiver)` or
    /// `<receiver_ty as core::ops::DerefMut>::deref_mut(&mut receiver)` returning `&target_ty` /
    /// `&mut target_ty`.
    fn lower_deref_trait_call(
        &mut self,
        receiver_ref: HirExpression,
        receiver_ty: &Type,
        target_ty: &Type,
        mutable: bool,
        span: Span,
    ) -> Result<HirExpression, CompileError> {
        let ret_ty = Type::Reference {
            mutable,
            inner: Box::new(target_ty.clone()),
        };
        if self.is_builtin_box(receiver_ty) {
            let method = if mutable { "deref_mut" } else { "deref" };
            let symbol = rils_builtins::builtin_member("Box", method)
                .and_then(|member| member.native_symbol)
                .ok_or_else(|| {
                    CompileError::new(format!("missing native symbol for `Box::{method}`"), span)
                })?;
            return Ok(HirExpression::CallNative {
                symbol: symbol.to_owned(),
                return_type: ret_ty,
                arguments: vec![receiver_ref],
                span,
            });
        }
        let (trait_name, method_name) = if mutable {
            ("DerefMut", "deref_mut")
        } else {
            ("Deref", "deref")
        };
        let required = Type::named(trait_name);
        let required = self
            .declaration_types
            .trait_instance(receiver_ty, &required)
            .unwrap_or(required);
        let callable = self
            .source_trait_callable(receiver_ty, &required, method_name)
            .or_else(|| {
                let qualified = Type::named(format!("core::ops::{trait_name}"));
                let qualified = self
                    .declaration_types
                    .trait_instance(receiver_ty, &qualified)
                    .unwrap_or(qualified);
                self.source_trait_callable(receiver_ty, &qualified, method_name)
            })
            .ok_or_else(|| {
                CompileError::new(
                    format!("type `{receiver_ty}` does not implement `{trait_name}`"),
                    span,
                )
            })?;
        let ref_ty = Type::Reference {
            mutable,
            inner: Box::new(receiver_ty.clone()),
        };
        let function = self.instantiate_with_owner(
            callable.function,
            &[ref_ty],
            Some(&ret_ty),
            &[],
            Some(receiver_ty),
            span,
        )?;
        Ok(HirExpression::Call {
            function,
            arguments: vec![receiver_ref],
            span,
        })
    }

    /// Peels a single reference or `Deref`/`DerefMut` layer from `current_ref: &current_ty`
    /// (or `&mut current_ty`), returning `Ok(Ok((next_ref, next_ty)))` on progress or
    /// `Ok(Err(current_ref))` when `current_ty` is not further dereferenceable.
    fn step_ref_deref(
        &mut self,
        current_ref: HirExpression,
        current_ty: &Type,
        mutable: bool,
        span: Span,
    ) -> Result<Result<(HirExpression, Type), HirExpression>, CompileError> {
        if let Type::Reference { inner, .. } = current_ty {
            let derefed = HirExpression::Unary {
                operator: UnaryOp::Dereference,
                operand: Box::new(current_ref),
                numeric: None,
                result_type: current_ty.clone(),
                span,
            };
            let reborrowed = HirExpression::Reborrow {
                reference: Box::new(derefed),
                mutable,
                span,
            };
            return Ok(Ok((reborrowed, (**inner).clone())));
        }
        if let Some(target_ty) = self.deref_target(current_ty) {
            let next_ref =
                self.lower_deref_trait_call(current_ref, current_ty, &target_ty, mutable, span)?;
            return Ok(Ok((next_ref, target_ty)));
        }
        Ok(Err(current_ref))
    }

    /// Lowers any place expression `expression` into a `HirExpression` of type `&T` or `&mut T`
    /// together with the inner `Type` `T`. Handles arbitrary nesting of `&`/`&mut`, `Deref`/`DerefMut`,
    /// `.field`, `.tuple_idx`, and `[i]`.
    pub(super) fn lower_place_to_ref(
        &mut self,
        expression: &'a Expr,
        mutable: bool,
    ) -> Result<(HirExpression, Type), CompileError> {
        let span = expression.span();
        if !self.contains_deref_trait(expression) {
            let ty = self.expression_type(expression).unwrap_or(Type::Unit);
            let expr = if self.is_local_place_root(expression) {
                match expression {
                    Expr::Variable { .. } | Expr::Path { .. } => HirExpression::BorrowLocal {
                        local: self.place(expression)?.local,
                        mutable,
                        span,
                    },
                    _ => HirExpression::BorrowPlace {
                        place: self.place(expression)?,
                        mutable,
                        span,
                    },
                }
            } else {
                HirExpression::BorrowTemporary {
                    value: Box::new(self.expression(expression)?),
                    mutable,
                    span,
                }
            };
            return Ok((expr, ty));
        }

        match expression {
            Expr::Unary {
                operator: UnaryOp::Dereference,
                operand,
                ..
            } => {
                let operand_ty = self.expression_type(operand).ok_or_else(|| {
                    CompileError::unsupported("dereference operand has no resolved type", span)
                })?;
                if let Type::Reference { inner, .. } = &operand_ty {
                    let inner_ref = if self.contains_deref_trait(operand) {
                        let (outer_ref, _) = self.lower_place_to_ref(operand, mutable)?;
                        HirExpression::Unary {
                            operator: UnaryOp::Dereference,
                            operand: Box::new(outer_ref),
                            numeric: None,
                            result_type: operand_ty.clone(),
                            span,
                        }
                    } else {
                        self.expression(operand)?
                    };
                    let reborrowed = HirExpression::Reborrow {
                        reference: Box::new(inner_ref),
                        mutable,
                        span,
                    };
                    return Ok((reborrowed, (**inner).clone()));
                }
                let target_ty = self.deref_target(&operand_ty).ok_or_else(|| {
                    CompileError::new(
                        format!("cannot dereference value of type `{operand_ty}`"),
                        span,
                    )
                })?;
                let (receiver_ref, _) = self.lower_place_to_ref(operand, mutable)?;
                let target_ref = self.lower_deref_trait_call(
                    receiver_ref,
                    &operand_ty,
                    &target_ty,
                    mutable,
                    span,
                )?;
                Ok((target_ref, target_ty))
            }
            Expr::Member { object, name, .. } => {
                let (mut current_ref, mut current_ty) = self.lower_place_to_ref(object, mutable)?;
                let mut visited = HashSet::new();
                for _ in 0..32 {
                    if !visited.insert(current_ty.to_string()) {
                        break;
                    }
                    if !matches!(current_ty, Type::Reference { .. })
                        && self.declaration_types.has_direct_field(&current_ty, name)
                    {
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
                let field_proj = match name.parse::<usize>() {
                    Ok(index) => HirProjection::TupleField(index),
                    Err(_) => self.record_field_projection(expression, object, name, span)?,
                };
                let field_ty = self.expression_type(expression).unwrap_or(Type::Unit);
                let projected = HirExpression::ProjectTemporary {
                    owner: Box::new(current_ref),
                    projections: vec![field_proj],
                    borrow: Some(mutable),
                    span,
                };
                Ok((projected, field_ty))
            }
            Expr::Index { object, index, .. } => {
                let (mut current_ref, mut current_ty) = self.lower_place_to_ref(object, mutable)?;
                let mut visited = HashSet::new();
                for _ in 0..32 {
                    if !visited.insert(current_ty.to_string()) {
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
                let index_expr = self.expression(index)?;
                let elem_ty = self.expression_type(expression).unwrap_or(Type::Unit);
                let projected = HirExpression::ProjectTemporary {
                    owner: Box::new(current_ref),
                    projections: vec![HirProjection::Index(Box::new(index_expr))],
                    borrow: Some(mutable),
                    span,
                };
                Ok((projected, elem_ty))
            }
            _ => unreachable!("contains_deref_trait only matches deref/member/index chains"),
        }
    }

    /// Lowers a method call receiver that crosses one or more `Deref`/`DerefMut` trait layers
    /// (or is rooted in a `Deref` place expression like `(*b).inner.method()`).
    pub(super) fn lower_deref_method_receiver(
        &mut self,
        object: &'a Expr,
        member: &str,
        receiver: ReceiverMode,
    ) -> Result<Option<HirExpression>, CompileError> {
        let Some(object_ty) = self.expression_type(object) else {
            return Ok(None);
        };
        let (target_ty, crossed_deref) = self
            .declaration_types
            .resolve_member_target(&object_ty, member);
        if !crossed_deref && !self.contains_deref_trait(object) {
            return Ok(None);
        }
        let span = object.span();
        let mutable = matches!(receiver, ReceiverMode::Reference { mutable: true });
        if !crossed_deref && matches!(receiver, ReceiverMode::Owned) {
            // `(*b).into_inner()` or similar owned call on a deref-rooted place: read the value.
            let (ref_expr, val_ty) = self.lower_place_to_ref(object, false)?;
            return Ok(Some(HirExpression::Unary {
                operator: UnaryOp::Dereference,
                operand: Box::new(ref_expr),
                numeric: None,
                result_type: val_ty,
                span,
            }));
        }
        let (mut current_ref, mut current_ty) = self.lower_place_to_ref(object, mutable)?;
        let mut visited = HashSet::new();
        for _ in 0..32 {
            if current_ty == target_ty || !visited.insert(current_ty.to_string()) {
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
        match receiver {
            ReceiverMode::Owned => Ok(Some(HirExpression::Unary {
                operator: UnaryOp::Dereference,
                operand: Box::new(current_ref),
                numeric: None,
                result_type: current_ty,
                span,
            })),
            ReceiverMode::Reference { .. } => Ok(Some(current_ref)),
        }
    }
}
