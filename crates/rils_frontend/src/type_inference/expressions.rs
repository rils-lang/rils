//! Infer expressions and propagate concrete contexts before storage construction.

use super::*;

impl Inferencer<'_> {
    pub(super) fn associated_owner(&self, segments: &[String], arguments: &[Type]) -> Option<Type> {
        let (_, owner) = segments.split_last()?;
        if owner.is_empty() {
            return None;
        }
        if owner == ["Self"] {
            return self.lookup("Self").map(|binding| binding.ty.clone());
        }
        Some(self.declaration_types.associated_owner(
            &Type::Named {
                name: owner.join("::"),
                arguments: arguments.to_vec(),
            },
            &self.module_path,
        ))
    }

    fn builtin_associated_owner(
        &self,
        segments: &[String],
        arguments: &[Type],
    ) -> Option<(&'static str, Vec<Type>)> {
        let owner = self.associated_owner(segments, arguments)?;
        if let Type::Named { name, .. } = &owner
            && self.declaration_types.is_declared_type(name)
        {
            return None;
        }
        let name = crate::standard_library::builtin_owner_name(&owner)?;
        let (_, arguments) = crate::standard_library::builtin_type_arguments(&owner)?;
        let arguments = arguments.into_iter().cloned().collect();
        Some((name, arguments))
    }

    fn builtin_associated_function_type(
        &self,
        segments: &[String],
        owner_arguments: &[Type],
        method_arguments: &[Type],
    ) -> Option<Type> {
        let mut owner = self.associated_owner(segments, owner_arguments)?;
        if let Type::Named { name, .. } = &owner
            && self.declaration_types.is_declared_type(name)
        {
            return None;
        }
        let owner_name = crate::standard_library::builtin_owner_name(&owner)?;
        if let Type::Named { arguments, .. } = &mut owner
            && arguments.is_empty()
        {
            *arguments = rils_builtins::builtin(owner_name)?
                .type_parameters
                .iter()
                .map(|name| Type::Variable((*name).into()))
                .collect();
        }
        let owner = self.declaration_types.resolve_canonical(&owner);
        let name = segments.last()?;
        let mut signature = crate::standard_library::builtin_associated_member_type(&owner, name)?;
        if !method_arguments.is_empty()
            && let Some(member) = crate::standard_library::builtin_member_for_type(&owner, name)
        {
            let substitutions = member
                .type_parameters
                .iter()
                .map(|name| (*name).to_owned())
                .zip(method_arguments.iter().map(|ty| self.syntax_type(ty)))
                .collect();
            signature = signature.substitute(&substitutions);
        }
        Some(signature)
    }

    fn builtin_receiver_call_type(&self, callee: &Expr, arguments: &[Type]) -> Option<Type> {
        let (segments, owner_arguments, method_arguments) = match callee {
            Expr::Path { segments, .. } => (segments, &[][..], &[][..]),
            Expr::GenericPath {
                segments,
                owner_arguments,
                arguments,
                ..
            } => (segments, owner_arguments.as_slice(), arguments.as_slice()),
            _ => return None,
        };
        let segments = self
            .host_types
            .resolved_expression_path(callee)
            .unwrap_or(segments);
        let owner = self.associated_owner(segments, owner_arguments)?;
        crate::standard_library::builtin_receiver_mode(&owner, segments.last()?)?;
        let signature =
            self.builtin_associated_function_type(segments, owner_arguments, method_arguments)?;
        let Type::Function {
            parameters: Some(parameters),
            ..
        } = &signature
        else {
            return None;
        };
        let mut substitutions = HashMap::new();
        for (parameter, argument) in parameters.iter().zip(arguments) {
            let argument =
                Self::callback_argument_type(&parameter.substitute(&substitutions), argument);
            infer_type_variables(parameter, &argument, &mut substitutions);
        }
        Some(signature.substitute(&substitutions))
    }

    pub(super) fn expression(&mut self, expression: &Expr, returns: &mut Vec<Type>) -> Type {
        let id = self.expression_ids.id(expression);
        let ty = self.expression_inner(expression, id, returns);
        let ty = self.declaration_types.resolve_canonical(&ty);
        // Member selection and the editor retain the caller's evidence even
        // when a parameter occurs inside a nominal receiver.
        let ty = match &ty {
            Type::Named { arguments, .. } if !arguments.is_empty() => {
                self.with_parameter_bounds(&ty)
            }
            Type::Reference { .. } => self.with_parameter_bounds(&ty),
            _ => ty,
        };
        if ty == Type::Unknown {
            self.record_unresolved_path(id, expression);
        }
        self.note_unknown_signature(&ty);
        self.remember_bound_receiver(id, &ty);
        self.result.expression_types_by_id.insert(id, ty.clone());
        ty
    }

    fn note_unknown_signature(&mut self, ty: &Type) {
        if let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = ty
            && (**return_type == Type::Unknown || parameters.contains(&Type::Unknown))
        {
            self.used_unknown_signature = true;
        }
    }

    pub(super) fn require_value_type(&mut self, expression: &Expr, subject: &'static str) {
        self.value_expressions.push((
            self.expression_ids.id(expression),
            expression.span(),
            subject,
        ));
    }

    fn expression_inner(&mut self, expression: &Expr, id: ExprId, returns: &mut Vec<Type>) -> Type {
        if let Some((identity, signature)) = crate::semantic::callee_span(expression)
            .and_then(|span| self.function_bindings.external(span))
        {
            if let Expr::GenericPath { arguments, .. } = expression
                && let crate::analysis::ExternalFunction::Builtin(path) = identity
                && let Some(declaration) = rils_builtins::builtin_function(path)
            {
                let substitutions = declaration
                    .type_parameters
                    .iter()
                    .map(|name| (*name).to_owned())
                    .zip(arguments.iter().map(|ty| self.syntax_type(ty)))
                    .collect();
                return signature.substitute(&substitutions);
            }
            return signature.clone();
        }
        if self.sum_constructor(expression) == Some("None") {
            self.result.sum_constructors.insert(id, "None");
            return self.sum_instance_type(expression, Type::Option(Box::new(Type::Unknown)));
        }
        match expression {
            Expr::Literal { value, .. } => literal_type(value, id),
            Expr::Variable { name, .. } => self
                .lookup(name)
                .map(|binding| binding.ty.clone())
                .or_else(|| {
                    self.declaration_types
                        .session_binding_type(name, &self.module_path)
                        .cloned()
                })
                .or_else(|| {
                    self.declaration_types
                        .function(name, &self.module_path)
                        .or_else(|| {
                            self.function_bindings
                                .get(name, expression.span())
                                .and_then(|definition| {
                                    self.declaration_types.function_by_definition(definition)
                                })
                        })
                        .map(|function| function.signature)
                })
                .or_else(|| {
                    self.declaration_types
                        .data_path(name, &self.module_path)
                        .map(|(_, item)| item.ty.clone())
                })
                .or_else(|| {
                    self.declaration_types
                        .variant_value_type(name, &self.module_path)
                })
                .unwrap_or(Type::Unknown),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                let (owner_arguments, method_arguments) = match expression {
                    Expr::GenericPath {
                        owner_arguments,
                        arguments,
                        ..
                    } => (owner_arguments.as_slice(), arguments.as_slice()),
                    _ => (&[][..], &[][..]),
                };
                let segments = self
                    .host_types
                    .resolved_expression_path(expression)
                    .unwrap_or(segments);
                let path = segments.join("::");
                if self
                    .declaration_types
                    .packages
                    .external_package_via_crate(&self.module_path, segments)
                    .is_some()
                {
                    self.record_unresolved_path(id, expression);
                    return Type::Unknown;
                }
                let source_function = match self.function_bindings.get(&path, expression.span()) {
                    Some(definition) => self.declaration_types.function_by_definition(definition),
                    None => self.declaration_types.function(&path, &self.module_path),
                };
                if let Some(declaration) = source_function {
                    let substitutions = declaration
                        .parameters
                        .iter()
                        .map(|parameter| parameter.name.clone())
                        .zip(method_arguments.iter().map(|ty| self.syntax_type(ty)))
                        .collect();
                    return self
                        .declaration_types
                        .resolve_canonical(&declaration.signature.substitute(&substitutions));
                }
                if let Some((_, item)) = self.declaration_types.data_path(&path, &self.module_path)
                {
                    return item.ty.clone();
                }
                if matches!(expression, Expr::Path { .. })
                    && let Some(definition) = self
                        .declaration_types
                        .direct_module_let(&path, &self.module_path)
                    && let Some(ty) = self.result.binding_types.get(&definition)
                {
                    return ty.clone();
                }
                let function_path = self
                    .declaration_types
                    .function_path(&path, &self.module_path);
                if let Expr::GenericPath { .. } = expression
                    && let Some(declaration) =
                        rils_builtins::builtin_function(function_path.as_deref().unwrap_or(&path))
                    && let Some(signature) =
                        crate::standard_library::standard_function_signature(declaration.path)
                {
                    let substitutions = declaration
                        .type_parameters
                        .iter()
                        .map(|name| (*name).to_owned())
                        .zip(method_arguments.iter().map(|ty| self.syntax_type(ty)))
                        .collect();
                    return signature.as_type().substitute(&substitutions);
                }
                if let [owner, member] = segments
                    && let Some(Binding {
                        ty: Type::BoundVariable { bounds, .. },
                        ..
                    }) = self.lookup(owner)
                {
                    let target = Type::Variable(owner.clone());
                    let bounds = bounds
                        .iter()
                        .map(|bound| self.syntax_type(bound))
                        .collect::<Vec<_>>();
                    let candidates = self
                        .declaration_types
                        .bound_member_candidates(&bounds, &target, member);
                    if let [(owner, signature)] = candidates.as_slice() {
                        if let Type::Named { name, .. } = owner
                            && !self.declaration_types.is_declared_type(name)
                            && let Some(trait_name) =
                                crate::standard_library::builtin_trait_name(name)
                            && let Type::Function {
                                parameters: Some(mut parameters),
                                return_type,
                            } = signature.clone()
                            && let Some(receiver) =
                                rils_builtins::builtin_member(trait_name, member)
                                    .and_then(|member| member.receiver)
                        {
                            parameters.insert(
                                0,
                                match receiver {
                                    rils_builtins::ReceiverMode::Owned => target,
                                    rils_builtins::ReceiverMode::Shared
                                    | rils_builtins::ReceiverMode::Mutable => Type::Reference {
                                        mutable: receiver == rils_builtins::ReceiverMode::Mutable,
                                        inner: Box::new(target),
                                    },
                                },
                            );
                            return Type::function(parameters, *return_type);
                        }
                        return signature.clone();
                    }
                }
                self.host_functions
                    .get(function_path.as_deref().unwrap_or(&path))
                    .cloned()
                    .map(|signature| signature.as_type())
                    .or_else(|| {
                        self.declared_associated_function_type(
                            id,
                            expression.span(),
                            segments,
                            owner_arguments,
                            method_arguments,
                        )
                    })
                    .or_else(|| {
                        self.builtin_associated_function_type(
                            segments,
                            owner_arguments,
                            method_arguments,
                        )
                    })
                    .or_else(|| crate::standard_library::standard_variant_type(&path))
                    .or_else(|| {
                        crate::standard_library::standard_function_signature(
                            function_path.as_deref().unwrap_or(&path),
                        )
                        .map(|signature| signature.as_type())
                    })
                    .or_else(|| {
                        self.declaration_types.variant_expression_type(
                            &path,
                            if segments.len() == 1 {
                                method_arguments
                            } else {
                                owner_arguments
                            },
                            &self.module_path,
                        )
                    })
                    .or_else(|| self.nominal_variant_type(expression))
                    .unwrap_or(Type::Unknown)
            }
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                member,
                ..
            } => {
                let target = self.syntax_type(target);
                let required = self.syntax_type(&Type::Named {
                    name: trait_name.clone(),
                    arguments: trait_arguments.clone(),
                });
                let required = self
                    .declaration_types
                    .trait_instance(&target, &required)
                    .unwrap_or(required);
                if let Some(signature) =
                    self.builtin_impl_function_type(&target, Some(&required), member, false)
                {
                    return signature;
                }
                let Type::Named { name, .. } = &required else {
                    return Type::Unknown;
                };
                if self.declaration_types.is_declared_type(name) {
                    return self
                        .declaration_types
                        .trait_member_type(&required, &target, member)
                        .unwrap_or(Type::Unknown);
                }
                let Some(trait_name) = crate::standard_library::builtin_trait_name(name)
                    .filter(|_| !self.declaration_types.is_declared_type(name))
                else {
                    return Type::Unknown;
                };
                let Some(Type::Function {
                    parameters: Some(mut parameters),
                    return_type,
                }) = self
                    .declaration_types
                    .trait_member_type(&required, &target, member)
                else {
                    return Type::Unknown;
                };
                if let Some(receiver) = rils_builtins::builtin_member(trait_name, member)
                    .and_then(|member| member.receiver)
                {
                    parameters.insert(
                        0,
                        match receiver {
                            rils_builtins::ReceiverMode::Owned => target,
                            rils_builtins::ReceiverMode::Shared
                            | rils_builtins::ReceiverMode::Mutable => Type::Reference {
                                mutable: receiver == rils_builtins::ReceiverMode::Mutable,
                                inner: Box::new(target),
                            },
                        },
                    );
                }
                Type::function(parameters, self.syntax_type(&return_type))
            }
            Expr::Cast {
                operand, target, ..
            } => {
                self.expression(operand, returns);
                self.syntax_type(target)
            }
            Expr::Member {
                object,
                name,
                arguments,
                ..
            } => {
                let object_type = self.expression(object, returns);
                let mut member = self.field_type(&object_type, name);
                let mut effective_object = object_type.clone();
                if member == Type::Unknown {
                    let resolved = self.resolve_type(&object_type);
                    if resolved != object_type {
                        let resolved_member = self.field_type(&resolved, name);
                        if resolved_member != Type::Unknown {
                            self.unify(&object_type, &resolved);
                            member = resolved_member;
                            effective_object = resolved;
                        }
                    }
                }
                if member == Type::Unknown {
                    let resolved = self.resolve_type(&object_type);
                    self.unresolved_member(id, expression.span(), name, &resolved);
                    return Type::Unknown;
                }
                if !arguments.is_empty()
                    && let Some(param_names) =
                        self.member_generic_parameter_names(&effective_object, name)
                {
                    let subs = param_names
                        .into_iter()
                        .zip(arguments.iter().map(|ty| self.syntax_type(ty)))
                        .collect();
                    member = self
                        .declaration_types
                        .resolve_canonical(&member.substitute(&subs));
                }
                member
            }
            Expr::Index { object, index, .. } => {
                let object = self.expression(object, returns);
                let resolved_object = self.resolve_type(&object);
                let object = self.declaration_types.peel_deref_chain(&resolved_object);
                let owner_name = crate::standard_library::builtin_owner_name(&object);
                if matches!(owner_name, Some("HashMap" | "BTreeMap"))
                    && let Type::Named { arguments, .. } = &object
                    && arguments.len() == 2
                {
                    let key_ty = self.resolve_type(&arguments[0]);
                    let value_ty = self.resolve_type(&arguments[1]);
                    let expected_key = if key_ty == Type::String {
                        Type::str_ref()
                    } else {
                        Type::Reference {
                            mutable: false,
                            inner: Box::new(key_ty),
                        }
                    };
                    let index_type = self.expression(index, returns);
                    self.unify(&index_type, &expected_key);
                    self.apply_expected_type(index, &expected_key);
                    return value_ty;
                }
                let index_type = self.expression(index, returns);
                let resolved_index = self.resolve_type(&index_type);
                let is_range_index = matches!(index.as_ref(), Expr::Range { .. })
                    || crate::standard_library::builtin_owner_name(&resolved_index)
                        == Some("Range");
                if is_range_index {
                    let expected_range = Type::Named {
                        name: "Range".into(),
                        arguments: vec![Type::USIZE],
                    };
                    self.unify(&index_type, &expected_range);
                    self.apply_expected_type(index, &expected_range);
                    return match object {
                        Type::Array { element, .. }
                        | Type::ArrayParameter { element, .. }
                        | Type::Slice(element) => Type::Slice(element),
                        Type::Named { arguments, .. } if owner_name == Some("Vec") => Type::Slice(
                            Box::new(arguments.into_iter().next().unwrap_or(Type::Unknown)),
                        ),
                        ty => {
                            let ty = self.resolve_type(&ty);
                            let span = expression.span();
                            self.unresolved.insert(
                                id,
                                (
                                    span,
                                    crate::analysis::AnalysisDiagnostic::error(
                                        format!("type `{ty}` does not support range indexing"),
                                        span,
                                    ),
                                ),
                            );
                            Type::Unknown
                        }
                    };
                }
                self.unify(&index_type, &Type::USIZE);
                self.apply_expected_type(index, &Type::USIZE);
                match object {
                    Type::Array { element, .. }
                    | Type::ArrayParameter { element, .. }
                    | Type::Slice(element) => *element,
                    Type::Named { arguments, .. } if owner_name == Some("Vec") => {
                        arguments.into_iter().next().unwrap_or(Type::Unknown)
                    }
                    ty => {
                        let ty = self.resolve_type(&ty);
                        let span = expression.span();
                        self.unresolved.insert(
                            id,
                            (
                                span,
                                crate::analysis::AnalysisDiagnostic::error(
                                    format!("type `{ty}` does not support indexing"),
                                    span,
                                ),
                            ),
                        );
                        Type::Unknown
                    }
                }
            }
            Expr::Tuple { elements, .. } => Type::Tuple(
                elements
                    .iter()
                    .map(|element| self.expression(element, returns))
                    .collect(),
            ),
            Expr::Array {
                elements, repeat, ..
            } => {
                let element_types: Vec<_> = elements
                    .iter()
                    .map(|element| self.expression(element, returns))
                    .collect();
                let element_type = (!element_types.is_empty())
                    .then(|| self.join_values(element_types, expression.span(), "array element"));
                let length = repeat
                    .as_ref()
                    .and_then(|repeat| match repeat.as_ref() {
                        Expr::Literal {
                            value: Literal::I32(value),
                            ..
                        } => usize::try_from(*value).ok(),
                        Expr::Literal {
                            value: Literal::Integer(value),
                            ..
                        } => usize::try_from(*value).ok(),
                        Expr::Literal {
                            value: Literal::Usize(value),
                            ..
                        } => Some(*value),
                        _ => None,
                    })
                    .unwrap_or(elements.len());
                if let Some(repeat) = repeat {
                    let repeat_type = self.expression(repeat, returns);
                    self.unify(&repeat_type, &Type::USIZE);
                }
                if let Some(element_type) = &element_type {
                    for element in elements {
                        self.apply_expected_type(element, element_type);
                        self.require_value_type(element, "array element");
                    }
                }
                Type::Array {
                    element: Box::new(element_type.unwrap_or(Type::Unknown)),
                    length,
                }
            }
            Expr::Try { operand, .. } => match self.expression(operand, returns) {
                Type::Result(ok, error) => {
                    returns.push(Type::Result(Box::new(Type::Unknown), error));
                    *ok
                }
                Type::Option(some) => {
                    returns.push(Type::Option(Box::new(Type::Unknown)));
                    *some
                }
                _ => Type::Unknown,
            },
            Expr::RecordLiteral { path, fields, span } => {
                self.record_literal(path, fields, *span, returns)
            }
            Expr::Assign { target, value, .. } => {
                let target = self.expression(target, returns);
                let value_type = self.expression(value, returns);
                self.unify(&target, &value_type);
                self.apply_expected_type(value, &target);
                Type::Unit
            }
            Expr::Borrow {
                mutable, target, ..
            } => {
                let inner = self.expression(target, returns);
                self.borrow_targets
                    .insert(id, self.expression_ids.id(target));
                Type::Reference {
                    mutable: *mutable,
                    inner: Box::new(inner),
                }
            }
            Expr::Unary {
                operator, operand, ..
            } => match operator {
                UnaryOp::Not | UnaryOp::Negate => {
                    let operand = self.expression(operand, returns);
                    self.unary_output(*operator, operand)
                }
                UnaryOp::Dereference => {
                    let operand_ty = self.expression(operand, returns);
                    let resolved = self.resolve_numeric_type(&operand_ty, false);
                    match resolved {
                        Type::Reference { inner, .. } => *inner,
                        other => self
                            .declaration_types
                            .deref_target(&other)
                            .unwrap_or(Type::Unknown),
                    }
                }
            },
            Expr::Binary {
                left,
                operator,
                right,
                ..
            } => {
                let left_type = self.expression(left, returns);
                let right_type = self.expression(right, returns);
                let left_unfixed = self.resolve_numeric_type(&left_type, false);
                let right_unfixed = self.resolve_numeric_type(&right_type, false);
                let is_shift = matches!(operator, BinaryOp::ShiftLeft | BinaryOp::ShiftRight);
                let is_bitwise = matches!(
                    operator,
                    BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor
                );
                if is_shift {
                    if left_unfixed.is_integer()
                        || matches!(left_unfixed, Type::IntegerInference(_))
                    {
                        if matches!(right_unfixed, Type::IntegerInference(_)) {
                            let shift_ty = Type::Integer(crate::types::IntegerType::U32);
                            self.unify(&right_type, &shift_ty);
                            self.apply_expected_type_mode(right, &shift_ty, false);
                        }
                        if matches!(left_unfixed, Type::IntegerInference(_)) {
                            return left_unfixed;
                        }
                    }
                } else {
                    let has_numeric_inference = if is_bitwise {
                        matches!(left_unfixed, Type::IntegerInference(_))
                            || matches!(right_unfixed, Type::IntegerInference(_))
                    } else {
                        matches!(
                            left_unfixed,
                            Type::IntegerInference(_) | Type::FloatInference(_)
                        ) || matches!(
                            right_unfixed,
                            Type::IntegerInference(_) | Type::FloatInference(_)
                        )
                    };
                    if has_numeric_inference {
                        self.unify(&left_type, &right_type);
                        let left_after = self.resolve_numeric_type(&left_type, false);
                        let right_after = self.resolve_numeric_type(&right_type, false);
                        if left_after == right_after {
                            let is_concrete = !matches!(
                                left_after,
                                Type::IntegerInference(_) | Type::FloatInference(_) | Type::Unknown
                            );
                            if is_concrete {
                                self.apply_expected_type_mode(left, &left_after, false);
                                self.apply_expected_type_mode(right, &right_after, false);
                            }
                            if rils_builtins::comparison_contract(*operator).is_some() {
                                return Type::Bool;
                            }
                            if matches!(
                                left_after,
                                Type::IntegerInference(_) | Type::FloatInference(_)
                            ) && rils_builtins::binary_operator_contract(*operator).is_some()
                            {
                                return left_after;
                            }
                        }
                    }
                }
                if let Some((trait_name, _)) = rils_builtins::comparison_contract(*operator) {
                    let target = self.resolve_type(&left_type);
                    let rhs = self.resolve_type(&right_type);
                    let required = Type::Named {
                        name: trait_name.into(),
                        arguments: vec![rhs],
                    };
                    if self.declaration_types.trait_obligation(&target, &required)
                        == crate::semantic::TraitObligation::Satisfied
                    {
                        return Type::Bool;
                    }
                }
                if let Some((trait_name, _)) = rils_builtins::binary_operator_contract(*operator) {
                    let left_resolved = self.resolve_type(&left_type);
                    let right_resolved = self.resolve_type(&right_type);
                    let constrained_left = match &left_resolved {
                        Type::Variable(name) => self
                            .lookup(name)
                            .map(|binding| binding.ty.clone())
                            .unwrap_or_else(|| left_resolved.clone()),
                        _ => left_resolved.clone(),
                    };
                    let effective_right = if *operator == BinaryOp::Add
                        && constrained_left == Type::String
                        && matches!(
                            &right_resolved,
                            Type::Reference {
                                mutable: false,
                                inner
                            } if matches!(inner.as_ref(), Type::String)
                        ) {
                        Type::str_ref()
                    } else {
                        right_resolved.clone()
                    };
                    let trait_type = Type::Named {
                        name: trait_name.into(),
                        arguments: vec![effective_right.clone()],
                    };
                    if self
                        .declaration_types
                        .trait_obligation(&constrained_left, &trait_type)
                        == crate::semantic::TraitObligation::Satisfied
                    {
                        let projection = Type::Associated {
                            base: Box::new(constrained_left),
                            trait_name: Some(trait_name.into()),
                            trait_arguments: vec![effective_right],
                            name: "Output".into(),
                            arguments: vec![],
                        };
                        return self.syntax_type(&projection);
                    }
                    if matches!(
                        left_resolved,
                        Type::Variable(_) | Type::BoundVariable { .. }
                    ) {
                        return Type::Unknown;
                    }
                }
                if is_shift {
                    return Type::Unknown;
                }
                self.unify(&left_type, &right_type);
                if let Some(expected) = merge_types(
                    &self.resolve_type(&left_type),
                    &self.resolve_type(&right_type),
                ) {
                    self.apply_expected_type_mode(left, &expected, false);
                    self.apply_expected_type_mode(right, &expected, false);
                }
                match operator {
                    BinaryOp::Equal
                    | BinaryOp::NotEqual
                    | BinaryOp::Greater
                    | BinaryOp::GreaterEqual
                    | BinaryOp::Less
                    | BinaryOp::LessEqual => Type::Bool,
                    _ => merge_types(&left_type, &right_type).unwrap_or(Type::Unknown),
                }
            }
            Expr::Logical { left, right, .. } => {
                self.expression(left, returns);
                self.expression(right, returns);
                Type::Bool
            }
            Expr::Range { start, end, .. } => {
                let start = self.expression(start, returns);
                let end = self.expression(end, returns);
                let item = self
                    .merge_inferred_types(&start, &end)
                    .unwrap_or(Type::Unknown);
                crate::standard_library::syntax_constructor_type("range", &[item.clone(), item])
                    .unwrap_or(Type::Unknown)
            }
            Expr::Call {
                callee, arguments, ..
            } => {
                let callee_type = self.expression(callee, returns);
                let has_closure_arg = arguments
                    .iter()
                    .any(|argument| matches!(argument, Expr::Closure { .. }));
                let mut argument_types = if has_closure_arg
                    && let Type::Function {
                        parameters: Some(params),
                        ..
                    } = &callee_type
                {
                    let mut types = vec![Type::Unknown; arguments.len()];
                    let mut initial_subs = HashMap::new();
                    for (index, argument) in arguments.iter().enumerate() {
                        if !matches!(argument, Expr::Closure { .. }) {
                            let ty = self.expression(argument, returns);
                            if let Some(parameter) = params.get(index) {
                                self.unify(parameter, &ty);
                                let resolved_param = self.resolve_numeric_type(parameter, false);
                                let arg_for_sub = Self::callback_argument_type(
                                    &resolved_param.substitute(&initial_subs),
                                    &ty,
                                );
                                infer_type_variables(
                                    &resolved_param,
                                    &arg_for_sub,
                                    &mut initial_subs,
                                );
                            }
                            types[index] = ty;
                        }
                    }
                    for (index, argument) in arguments.iter().enumerate() {
                        if matches!(argument, Expr::Closure { .. }) {
                            let expected = params.get(index).map(|p| p.substitute(&initial_subs));
                            let ty = self.infer_closure(argument, expected.as_ref());
                            if let Some(parameter) = params.get(index) {
                                let resolved_param = self.resolve_numeric_type(parameter, false);
                                let arg_for_sub = Self::callback_argument_type(
                                    &resolved_param.substitute(&initial_subs),
                                    &ty,
                                );
                                infer_type_variables(
                                    &resolved_param,
                                    &arg_for_sub,
                                    &mut initial_subs,
                                );
                            }
                            types[index] = ty;
                        }
                    }
                    types
                } else {
                    arguments
                        .iter()
                        .map(|argument| self.expression(argument, returns))
                        .collect::<Vec<_>>()
                };
                if let Some(pending) = self
                    .pending_inherent_bounds
                    .get_mut(&self.expression_ids.id(callee))
                {
                    pending.call = Some((
                        id,
                        arguments
                            .iter()
                            .zip(&argument_types)
                            .map(|(arg, ty)| (self.expression_ids.id(arg), ty.clone()))
                            .collect(),
                    ));
                }
                let is_integer_try_from = match callee.as_ref() {
                    Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                        segments.last().is_some_and(|member| member == "try_from")
                            && self
                                .associated_owner(segments, &[])
                                .is_some_and(|owner| matches!(owner, Type::Integer(_)))
                    }
                    _ => false,
                };
                let callee_type = self
                    .partial_member_call_type(callee, &argument_types, id)
                    .or_else(|| self.associated_trait_call_type(callee, &argument_types))
                    .or_else(|| {
                        (callee_type == Type::Unknown)
                            .then(|| self.constrained_member_call_type(callee, &argument_types))
                            .flatten()
                    })
                    .or_else(|| self.trait_call_type(callee, &argument_types))
                    .or_else(|| self.builtin_receiver_call_type(callee, &argument_types))
                    .unwrap_or(callee_type);
                let callee_type = if is_integer_try_from
                    && self
                        .associated_trait_call_type(callee, &argument_types)
                        .is_none()
                {
                    Type::Unknown
                } else {
                    callee_type
                };
                if matches!(callee_type, Type::Function { .. }) {
                    self.unresolved.remove(&self.expression_ids.id(callee));
                }
                self.note_unknown_signature(&callee_type);
                self.result
                    .expression_types_by_id
                    .insert(self.expression_ids.id(callee), callee_type.clone());
                if let Type::Function {
                    parameters: Some(parameters),
                    ..
                } = &callee_type
                {
                    let mut substitutions = HashMap::new();
                    for (parameter, argument_type) in parameters.iter().zip(&argument_types) {
                        self.unify(parameter, argument_type);
                        let parameter = self.resolve_numeric_type(parameter, false);
                        let argument_type = Self::callback_argument_type(
                            &parameter.substitute(&substitutions),
                            argument_type,
                        );
                        infer_type_variables(&parameter, &argument_type, &mut substitutions);
                    }
                    for ((parameter, argument_type), argument) in parameters
                        .iter()
                        .zip(argument_types.iter_mut())
                        .zip(arguments)
                    {
                        let expected = parameter.substitute(&substitutions);
                        self.unify(&expected, argument_type);
                        let allow_reborrow = matches!(parameter, Type::Reference { .. });
                        self.apply_expected_type_mode(argument, &expected, allow_reborrow);
                        if matches!(argument, Expr::Closure { .. })
                            && let Some(updated) = self
                                .result
                                .expression_types_by_id
                                .get(&self.expression_ids.id(argument))
                                .cloned()
                        {
                            *argument_type = updated;
                        }
                    }
                }
                if let Some(ty) = self.tuple_variant_type(callee, arguments, &argument_types) {
                    self.unresolved.remove(&self.expression_ids.id(callee));
                    return ty;
                }
                if let Some(name) = self.sum_constructor(callee).filter(|name| *name != "None") {
                    self.result.sum_constructors.insert(id, name);
                    let payload =
                        Box::new(argument_types.first().cloned().unwrap_or(Type::Unknown));
                    let inferred = match name {
                        "Some" => Type::Option(payload),
                        "Ok" => Type::Result(payload, Box::new(Type::Unknown)),
                        "Err" => Type::Result(Box::new(Type::Unknown), payload),
                        _ => unreachable!(),
                    };
                    return self.sum_instance_type(callee, inferred);
                }
                let mut result = self.call_result(&callee_type, &argument_types);
                let mut had_unbound_method_generic = false;
                if let Expr::Member {
                    object,
                    name,
                    arguments: turbofish,
                    ..
                } = callee.as_ref()
                    && turbofish.is_empty()
                    && let Some(object_ty) = self
                        .result
                        .expression_types_by_id
                        .get(&self.expression_ids.id(object))
                        .cloned()
                    && let Some(param_names) = self.member_generic_parameter_names(&object_ty, name)
                    && let Type::Function {
                        parameters: Some(formal),
                        ..
                    } = &callee_type
                {
                    // Replace return-only unbound method-level type parameters (such as `B`
                    // in `Iterator::collect<B>`) with `Type::Unknown` so inference either
                    // resolves them from context or diagnoses them cleanly without altering
                    // argument-inferred methods like `Option::and_then<U>`.
                    let mut bound_by_args = HashMap::new();
                    for (expected, actual) in formal.iter().zip(&argument_types) {
                        infer_type_variables(expected, actual, &mut bound_by_args);
                    }
                    let resolved_object = self
                        .bound_receiver(&object_ty)
                        .unwrap_or_else(|| self.declaration_types.resolve_canonical(&object_ty));
                    let inferred_by_item = matches!(name.as_str(), "copied" | "cloned")
                        && crate::standard_library::iterator_copied_or_cloned_item(
                            &self.declaration_types,
                            &resolved_object,
                            name,
                        )
                        .is_some();
                    let unbound: HashMap<String, Type> = param_names
                        .into_iter()
                        .filter(|param| {
                            !(inferred_by_item && param == "T")
                                && !bound_by_args.contains_key(param)
                                && {
                                    let probe = HashMap::from([(param.clone(), Type::Unknown)]);
                                    formal.iter().all(|p| p.substitute(&probe) == *p)
                                }
                        })
                        .map(|param| (param, Type::Unknown))
                        .collect();
                    if !unbound.is_empty() {
                        let replaced = collapse_unknown_associated(result.substitute(&unbound));
                        if replaced != result {
                            had_unbound_method_generic = true;
                            result = replaced;
                        }
                    }
                }
                if result == Type::Unknown {
                    self.check_call_target(callee, &callee_type);
                }
                let is_return_inferred_member = matches!(
                    callee.as_ref(),
                    Expr::Member { name, .. } if matches!(name.as_str(), "into" | "try_into")
                );
                if !result.is_type_witness()
                    && matches!(callee_type, Type::Function { .. })
                    && !self
                        .unresolved
                        .contains_key(&self.expression_ids.id(callee))
                    && (had_unbound_method_generic
                        || is_return_inferred_member
                        || self.is_receiverless_trait_path(callee))
                {
                    self.require_value_type(expression, "call result");
                }
                if let Expr::Path { segments, .. } = callee.as_ref()
                    && let Some((owner, owner_arguments)) =
                        self.builtin_associated_owner(segments, &[])
                    && let Some(declaration) = rils_builtins::builtin(owner)
                    && let Some(member) = segments.last().and_then(|name| declaration.member(name))
                {
                    let formal = match &callee_type {
                        Type::Function {
                            parameters: Some(parameters),
                            ..
                        } => parameters.as_slice(),
                        _ => &[],
                    };
                    // Declaration parameters not mentioned in any input parameter
                    // (e.g. `Vec::new()` or `Vec::with_capacity(n)`) remain inference
                    // holes for a later annotation or method call instead of retaining
                    // the declaration's variable names.
                    let substitutions = declaration
                        .type_parameters
                        .iter()
                        .skip(owner_arguments.len())
                        .chain(member.type_parameters)
                        .filter(|parameter| {
                            let probe = HashMap::from([((**parameter).to_owned(), Type::Unknown)]);
                            formal.iter().all(|p| p.substitute(&probe) == *p)
                        })
                        .map(|parameter| ((*parameter).to_owned(), Type::Unknown))
                        .collect::<HashMap<_, _>>();
                    if !substitutions.is_empty() || arguments.is_empty() {
                        return calls::map_type(&result.substitute(&substitutions), &mut |ty| {
                            matches!(ty, Type::Variable(name) if name.starts_with("#alias:"))
                                .then_some(Type::Unknown)
                        });
                    }
                }
                result
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(condition, returns);
                let then_type = self.block(then_branch, returns);
                let else_type = else_branch
                    .as_ref()
                    .map_or(Type::Unit, |branch| self.expression(branch, returns));
                let merged = if crate::control_flow::block_diverges(then_branch) {
                    else_type
                } else if else_branch
                    .as_deref()
                    .is_some_and(crate::control_flow::expression_diverges)
                {
                    then_type
                } else if else_branch.is_some() {
                    self.join_values([then_type, else_type], expression.span(), "if branch")
                } else {
                    self.merge_inferred_types(&then_type, &else_type)
                        .unwrap_or(Type::Unknown)
                };
                self.apply_expected_block_tail(then_branch, &merged);
                if let Some(branch) = else_branch {
                    self.apply_expected_type(branch, &merged);
                    if let Some(Stmt::Expr {
                        expression,
                        terminated: false,
                    }) = then_branch.statements.last()
                    {
                        self.require_value_type(expression, "if branch");
                    }
                    self.require_value_type(branch, "else branch");
                }
                merged
            }
            Expr::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
                ..
            } => {
                let value_type = self.expression(value, returns);
                let resolved_value_type = self.resolve_type(&value_type);
                self.maybe_record_pattern_reborrow(value, pattern, &resolved_value_type);
                let then_type = self.with_scope_value(|inferencer| {
                    inferencer.infer_pattern(pattern, &value_type);
                    inferencer.block_contents(then_branch, returns)
                });
                let else_type = else_branch
                    .as_ref()
                    .map_or(Type::Unit, |branch| self.expression(branch, returns));
                let merged = if crate::control_flow::block_diverges(then_branch) {
                    else_type
                } else if else_branch
                    .as_deref()
                    .is_some_and(crate::control_flow::expression_diverges)
                {
                    then_type
                } else if else_branch.is_some() {
                    self.join_values([then_type, else_type], expression.span(), "if let branch")
                } else {
                    self.merge_inferred_types(&then_type, &else_type)
                        .unwrap_or(Type::Unknown)
                };
                self.apply_expected_block_tail(then_branch, &merged);
                if let Some(branch) = else_branch {
                    self.apply_expected_type(branch, &merged);
                    if let Some(Stmt::Expr {
                        expression,
                        terminated: false,
                    }) = then_branch.statements.last()
                    {
                        self.require_value_type(expression, "if let branch");
                    }
                    self.require_value_type(branch, "else branch");
                }
                merged
            }
            Expr::Match { value, arms, .. } => {
                let value_type = self.expression(value, returns);
                let resolved_value_type = self.resolve_type(&value_type);
                let mut arm_types = Vec::new();
                for arm in arms {
                    let ty = self.with_scope_value(|inferencer| {
                        inferencer.infer_pattern(&arm.pattern, &value_type);
                        if let Some(guard) = &arm.guard {
                            let guard_ty = inferencer.expression(guard, returns);
                            inferencer.unify(&guard_ty, &Type::Bool);
                        }
                        inferencer.expression(&arm.expression, returns)
                    });
                    if !crate::control_flow::expression_diverges(&arm.expression) {
                        arm_types.push(ty);
                    }
                }
                if matches!(resolved_value_type, Type::Reference { mutable: true, .. })
                    && !arms.is_empty()
                    && arms
                        .iter()
                        .all(|arm| self.pattern_destructures_ref(&arm.pattern))
                {
                    self.record_implicit_reborrow(value, &resolved_value_type);
                }
                let merged = self.join_values(arm_types, expression.span(), "match arm");
                for arm in arms {
                    if crate::control_flow::expression_diverges(&arm.expression) {
                        continue;
                    }
                    self.apply_expected_type(&arm.expression, &merged);
                    self.require_value_type(&arm.expression, "match arm");
                }
                merged
            }
            Expr::Closure { .. } => self.infer_closure(expression, None),
            Expr::Block(block) => self.block(block, returns),
        }
    }

    pub(super) fn expected_callable_signature(
        &mut self,
        expected: &Type,
    ) -> Option<(Option<Vec<Type>>, Option<Type>)> {
        let resolved = self.resolve_type(expected);
        match resolved {
            Type::Function {
                parameters,
                return_type,
            } => Some((parameters, is_known(&return_type).then_some(*return_type))),
            Type::BoundVariable { bounds, .. } => bounds.iter().find_map(|bound| {
                let bound = self.declaration_types.resolve_canonical(bound);
                let Type::Function {
                    parameters,
                    return_type,
                } = crate::semantic::callable_contract_signature(&bound)?
                else {
                    return None;
                };
                let parameters = parameters.map(|ps| {
                    ps.into_iter()
                        .map(|p| self.declaration_types.resolve_canonical(&p))
                        .collect()
                });
                let return_type = self.declaration_types.resolve_canonical(&return_type);
                Some((parameters, is_known(&return_type).then_some(return_type)))
            }),
            Type::Reference { inner, .. } => self.expected_callable_signature(&inner),
            _ => None,
        }
    }

    pub(super) fn infer_closure(&mut self, expression: &Expr, expected: Option<&Type>) -> Type {
        let Expr::Closure {
            parameters,
            return_type,
            body,
            span,
            ..
        } = expression
        else {
            unreachable!("infer_closure requires Expr::Closure");
        };
        let id = self.expression_ids.id(expression);
        self.unresolved.retain(|_, (err_span, _)| {
            !(err_span.source == span.source
                && err_span.start >= span.start
                && err_span.end <= span.end)
        });
        let (expected_params, expected_ret) = expected
            .and_then(|ty| self.expected_callable_signature(ty))
            .unwrap_or((None, None));
        let initial_param_types: Vec<Type> = parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                if let Some(annotation) = &parameter.type_annotation {
                    self.declaration_types
                        .resolve_canonical(&self.syntax_type(annotation))
                } else if let Some(expected_ty) = expected_params
                    .as_ref()
                    .and_then(|params| params.get(index))
                    .filter(|ty| is_known(ty) && !matches!(ty, Type::Variable(_)))
                {
                    self.declaration_types.resolve_canonical(expected_ty)
                } else {
                    Type::Unknown
                }
            })
            .collect();
        let declared_return = return_type.as_ref().map(|ty| self.syntax_type(ty));
        let resolved_return = self.with_scope_value(|inferencer| {
            for (parameter, param_ty) in parameters.iter().zip(&initial_param_types) {
                inferencer.define_binding(
                    &parameter.name,
                    parameter.span,
                    Binding {
                        constructor: None,
                        ty: param_ty.clone(),
                    },
                );
                if parameter.type_annotation.is_none() {
                    inferencer.track_inferred_binding(
                        &parameter.name,
                        parameter.span,
                        parameter.span,
                        None,
                    );
                    if !parameter.name.starts_with("#rils_")
                        && !inferencer.hint_sites.iter().any(
                            |site| matches!(site, HintSite::Binding(s) if *s == parameter.span),
                        )
                    {
                        inferencer
                            .hint_sites
                            .push(HintSite::Binding(parameter.span));
                    }
                }
            }
            let saved_loops = std::mem::take(&mut inferencer.loop_breaks);
            let mut explicit_returns = Vec::new();
            let tail = inferencer.block_contents(body, &mut explicit_returns);
            inferencer.loop_breaks = saved_loops;
            let resolved = declared_return.clone().unwrap_or_else(|| {
                let inferred = inferencer.inferred_return(explicit_returns, tail, body.span);
                if let Some(exp_ret) = expected_ret
                    .as_ref()
                    .filter(|ty| ty.is_type_witness() && !matches!(ty, Type::Variable(_)))
                    && let Some(merged) = inferencer.merge_inferred_types(&inferred, exp_ret)
                {
                    merged
                } else {
                    inferred
                }
            });
            inferencer.apply_function_return_type(body, &resolved);
            resolved
        });
        let final_param_types: Vec<Type> = parameters
            .iter()
            .zip(initial_param_types)
            .map(|(parameter, ty)| {
                if parameter.type_annotation.is_none() {
                    self.result
                        .binding_types
                        .get(&parameter.span)
                        .cloned()
                        .unwrap_or(ty)
                } else {
                    ty
                }
            })
            .collect();
        let signature = Type::function(final_param_types, resolved_return);
        self.result
            .expression_types_by_id
            .insert(id, signature.clone());
        signature
    }
}

fn collapse_unknown_associated(ty: Type) -> Type {
    match ty {
        Type::Associated { base, .. } if !base.is_type_witness() => Type::Unknown,
        Type::Associated {
            base,
            trait_name,
            trait_arguments,
            name,
            arguments,
        } => {
            let base = collapse_unknown_associated(*base);
            if !base.is_type_witness() {
                Type::Unknown
            } else {
                Type::Associated {
                    base: Box::new(base),
                    trait_name,
                    trait_arguments: trait_arguments
                        .into_iter()
                        .map(collapse_unknown_associated)
                        .collect(),
                    name,
                    arguments: arguments
                        .into_iter()
                        .map(collapse_unknown_associated)
                        .collect(),
                }
            }
        }
        Type::Option(inner) => Type::Option(Box::new(collapse_unknown_associated(*inner))),
        Type::Result(ok, err) => Type::Result(
            Box::new(collapse_unknown_associated(*ok)),
            Box::new(collapse_unknown_associated(*err)),
        ),
        Type::Tuple(elements) => Type::Tuple(
            elements
                .into_iter()
                .map(collapse_unknown_associated)
                .collect(),
        ),
        Type::Array { element, length } => Type::Array {
            element: Box::new(collapse_unknown_associated(*element)),
            length,
        },
        Type::ArrayParameter { element, length } => Type::ArrayParameter {
            element: Box::new(collapse_unknown_associated(*element)),
            length,
        },
        Type::Slice(element) => Type::Slice(Box::new(collapse_unknown_associated(*element))),
        Type::Reference { mutable, inner } => Type::Reference {
            mutable,
            inner: Box::new(collapse_unknown_associated(*inner)),
        },
        Type::Named { name, arguments } => Type::Named {
            name,
            arguments: arguments
                .into_iter()
                .map(collapse_unknown_associated)
                .collect(),
        },
        other => other,
    }
}
