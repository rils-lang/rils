//! Propagate a checked context type to constructors that cannot infer it alone.

use super::*;

mod calls;
mod returns;

impl Inferencer<'_> {
    pub(super) fn apply_expected_type(&mut self, expression: &Expr, expected: &Type) {
        self.apply_expected_type_mode(expression, expected, true);
    }

    pub(super) fn apply_expected_type_mode(
        &mut self,
        expression: &Expr,
        expected: &Type,
        allow_reborrow: bool,
    ) {
        let expected = self.resolve_numeric_type(expected, false);
        if allow_reborrow {
            self.record_implicit_reborrow(expression, &expected);
        }
        if self.sum_constructor(expression) == Some("None") {
            if matches!(expected, Type::Option(_)) && is_known(&expected) {
                let id = self.expression_ids.id(expression);
                self.result.expression_types_by_id.insert(id, expected);
            }
            return;
        }
        if let Expr::Call {
            callee, arguments, ..
        } = expression
        {
            self.apply_expected_call(expression, callee, arguments, &expected);
        }
        match (expression, &expected) {
            (Expr::Literal { .. }, _) => self.record_compatible_type(expression, &expected),
            (
                Expr::Path { .. }
                | Expr::GenericPath { .. }
                | Expr::QualifiedPath { .. }
                | Expr::Member { .. },
                Type::Function { .. },
            ) => {
                self.record_compatible_type(expression, &expected);
            }
            (Expr::Variable { name, .. }, _) => {
                if self.variant_references.contains(&expression.span())
                    && self
                        .declaration_types
                        .variant(name, &self.module_path)
                        .is_some()
                {
                    // Specialize an imported generic constructor at this use;
                    // another use can construct a different enum instantiation.
                    self.record_compatible_type(expression, &expected);
                    return;
                }
                let Some(index) = self
                    .scopes
                    .iter()
                    .rposition(|scope| scope.contains_key(name))
                else {
                    return;
                };
                let actual = self.scopes[index][name].ty.clone();
                if matches!(
                    (&actual, &expected),
                    (Type::Function { .. }, Type::Function { .. })
                ) && !self.inferred_bindings[index].contains_key(name)
                    && (matches!(
                        &actual,
                        Type::Function {
                            parameters: None,
                            ..
                        }
                    ) || self
                        .declaration_types
                        .function(name, &self.module_path)
                        .is_some())
                {
                    // A declaration with no fixed parameter list (for example
                    // a host overload set) specializes at each use, not in the
                    // imported binding shared by subsequent contexts.
                    self.record_compatible_type(expression, &expected);
                    return;
                }
                let Some(ty) = self.merge_inferred_types(&actual, &expected) else {
                    return;
                };
                self.scopes[index]
                    .get_mut(name)
                    .expect("resolved binding")
                    .ty = ty.clone();
                self.record_compatible_type(expression, &ty);
                if let Some((span, initializer)) = self.inferred_bindings[index].get(name).copied()
                {
                    if let Some(initializer) = initializer {
                        self.result
                            .expression_types_by_id
                            .insert(initializer, ty.clone());
                        if let Type::Reference { inner, .. } = &ty
                            && let Some(&target_id) = self.borrow_targets.get(&initializer)
                        {
                            self.result
                                .expression_types_by_id
                                .insert(target_id, (**inner).clone());
                        }
                    }
                    self.result.binding_types.insert(span, ty);
                }
            }
            (Expr::Borrow { target, .. }, Type::Reference { inner, .. }) => {
                if let Type::Slice(elem) = inner.as_ref() {
                    let target_id = self.expression_ids.id(target);
                    let target_ty = self
                        .result
                        .expression_types_by_id
                        .get(&target_id)
                        .cloned()
                        .map(|ty| self.resolve_type(&ty));
                    if let Some(Type::Named { name, .. }) = &target_ty
                        && crate::standard_library::builtin_owner_name(target_ty.as_ref().unwrap())
                            == Some("Vec")
                    {
                        let vec_expected = Type::Named {
                            name: name.clone(),
                            arguments: vec![(**elem).clone()],
                        };
                        self.apply_expected_type_mode(target, &vec_expected, false);
                    } else {
                        self.apply_expected_type_mode(target, inner, false);
                    }
                } else if matches!(inner.as_ref(), Type::Str) {
                    let target_id = self.expression_ids.id(target);
                    let target_ty = self
                        .result
                        .expression_types_by_id
                        .get(&target_id)
                        .cloned()
                        .map(|ty| self.resolve_type(&ty));
                    if target_ty == Some(Type::String) {
                        self.apply_expected_type_mode(target, &Type::String, false);
                    } else {
                        self.apply_expected_type_mode(target, inner, false);
                    }
                } else {
                    self.apply_expected_type_mode(target, inner, false);
                }
                self.record_compatible_type(expression, &expected);
            }
            (
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                },
                _,
            ) => {
                let operand_id = self.expression_ids.id(operand);
                if let Some(Type::Reference { mutable, .. }) =
                    self.result.expression_types_by_id.get(&operand_id).cloned()
                {
                    self.apply_expected_type_mode(
                        operand,
                        &Type::Reference {
                            mutable,
                            inner: Box::new(expected.clone()),
                        },
                        false,
                    );
                    self.record_compatible_type(expression, &expected);
                }
            }
            (Expr::Try { operand, .. }, _) => {
                let id = self.expression_ids.id(operand);
                match self.result.expression_types_by_id.get(&id).cloned() {
                    Some(Type::Result(_, error)) => {
                        self.apply_expected_type(
                            operand,
                            &Type::Result(Box::new(expected.clone()), error),
                        );
                        self.record_compatible_type(expression, &expected);
                    }
                    Some(Type::Option(_)) => {
                        self.apply_expected_type(
                            operand,
                            &Type::Option(Box::new(expected.clone())),
                        );
                        self.record_compatible_type(expression, &expected);
                    }
                    _ => {}
                }
            }
            (
                Expr::Unary {
                    operator: crate::ast::UnaryOp::Negate,
                    operand,
                    ..
                },
                _,
            ) if expected.is_integer() || expected.is_float() => {
                self.apply_expected_type_mode(operand, &expected, false);
                self.record_compatible_type(expression, &expected);
            }
            (
                Expr::Unary {
                    operator: crate::ast::UnaryOp::Not,
                    operand,
                    ..
                },
                _,
            ) if expected.is_integer() || expected == Type::Bool => {
                self.apply_expected_type_mode(operand, &expected, false);
                self.record_compatible_type(expression, &expected);
            }
            (
                Expr::Binary {
                    left,
                    operator: crate::ast::BinaryOp::ShiftLeft | crate::ast::BinaryOp::ShiftRight,
                    right,
                    ..
                },
                _,
            ) if expected.is_integer() => {
                self.apply_expected_type_mode(left, &expected, false);
                self.apply_expected_type_mode(
                    right,
                    &Type::Integer(crate::types::IntegerType::U32),
                    false,
                );
                self.record_compatible_type(expression, &expected);
            }
            (
                Expr::Binary {
                    left,
                    operator:
                        crate::ast::BinaryOp::BitAnd
                        | crate::ast::BinaryOp::BitOr
                        | crate::ast::BinaryOp::BitXor,
                    right,
                    ..
                },
                _,
            ) if expected.is_integer() || expected == Type::Bool => {
                self.apply_expected_type_mode(left, &expected, false);
                self.apply_expected_type_mode(right, &expected, false);
                self.record_compatible_type(expression, &expected);
            }
            (
                Expr::Binary {
                    left,
                    operator:
                        crate::ast::BinaryOp::Add
                        | crate::ast::BinaryOp::Subtract
                        | crate::ast::BinaryOp::Multiply
                        | crate::ast::BinaryOp::Divide
                        | crate::ast::BinaryOp::Remainder,
                    right,
                    ..
                },
                _,
            ) if expected.is_integer() || expected.is_float() => {
                self.apply_expected_type_mode(left, &expected, false);
                self.apply_expected_type_mode(right, &expected, false);
                self.record_compatible_type(expression, &expected);
            }
            (Expr::Range { start, end, .. }, Type::Named { arguments, .. })
                if crate::standard_library::builtin_owner_name(&expected) == Some("Range")
                    && arguments.len() == 1 =>
            {
                let item = &arguments[0];
                self.apply_expected_type_mode(start, item, false);
                self.apply_expected_type_mode(end, item, false);
                self.record_compatible_type(expression, &expected);
            }
            (Expr::RecordLiteral { path, fields, .. }, Type::Named { name, arguments })
                if is_known(&expected) =>
            {
                let id = self.expression_ids.id(expression);
                if self
                    .result
                    .expression_types_by_id
                    .get(&id)
                    .is_none_or(|actual| merge_types(actual, &expected).is_none())
                {
                    return;
                }
                let Some(definition) = self.types.get(name).cloned() else {
                    return;
                };
                let substitutions = definition
                    .generic_parameters
                    .iter()
                    .cloned()
                    .zip(arguments.iter().cloned())
                    .collect();
                let declared = path
                    .last()
                    .and_then(|variant| definition.variants.get(variant))
                    .and_then(|variant| match variant {
                        VariantDefinition::Record(fields) => Some(fields),
                        _ => None,
                    })
                    .unwrap_or(&definition.fields);
                for field in fields {
                    if let Some(ty) = declared.get(&field.name) {
                        self.apply_expected_type(&field.value, &ty.substitute(&substitutions));
                    }
                }
                self.result.expression_types_by_id.insert(id, expected);
            }
            (
                Expr::Call {
                    callee,
                    arguments: values,
                    ..
                },
                Type::Named { name, arguments },
            ) if is_known(&expected)
                && self
                    .nominal_variant_type(callee)
                    .is_some_and(|actual| merge_types(&actual, &expected).is_some()) =>
            {
                let Some(definition) = self.types.get(name).cloned() else {
                    return;
                };
                let path = match callee.as_ref() {
                    Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => segments,
                    _ => return,
                };
                let Some(VariantDefinition::Tuple(fields)) = path
                    .last()
                    .and_then(|variant| definition.variants.get(variant))
                else {
                    return;
                };
                let substitutions = definition
                    .generic_parameters
                    .iter()
                    .cloned()
                    .zip(arguments.iter().cloned())
                    .collect();
                for (value, ty) in values.iter().zip(fields) {
                    self.apply_expected_type(value, &ty.substitute(&substitutions));
                }
                let id = self.expression_ids.id(expression);
                self.result.expression_types_by_id.insert(id, expected);
            }
            (Expr::Path { .. } | Expr::GenericPath { .. }, Type::Named { .. })
                if is_known(&expected)
                    && self
                        .nominal_variant_type(expression)
                        .is_some_and(|actual| merge_types(&actual, &expected).is_some()) =>
            {
                let id = self.expression_ids.id(expression);
                self.result.expression_types_by_id.insert(id, expected);
            }
            (
                Expr::Call {
                    callee, arguments, ..
                },
                _,
            ) if arguments.is_empty() && self.native_self_factory_matches(callee, &expected) => {
                self.record_compatible_type(expression, &expected);
            }
            (Expr::Call { arguments, .. }, Type::Option(inner))
                if self
                    .result
                    .sum_constructors
                    .get(&self.expression_ids.id(expression))
                    == Some(&"Some") =>
            {
                if let Some(argument) = arguments.first() {
                    self.apply_expected_type(argument, inner);
                }
                self.record_compatible_type(expression, &expected);
            }
            (Expr::Call { arguments, .. }, Type::Result(ok, error)) => {
                let ty = match self
                    .result
                    .sum_constructors
                    .get(&self.expression_ids.id(expression))
                {
                    Some(&"Ok") => ok,
                    Some(&"Err") => error,
                    _ => return,
                };
                if let Some(argument) = arguments.first() {
                    self.apply_expected_type(argument, ty);
                }
                self.record_compatible_type(expression, &expected);
            }
            (Expr::Tuple { elements, .. }, Type::Tuple(types)) => {
                for (element, expected) in elements.iter().zip(types) {
                    self.apply_expected_type(element, expected);
                }
                self.record_compatible_type(expression, &expected);
            }
            (
                Expr::Array { elements, .. },
                Type::Array { element, .. }
                | Type::ArrayParameter { element, .. }
                | Type::Slice(element),
            ) => {
                for value in elements {
                    self.apply_expected_type(value, element);
                }
                let id = self.expression_ids.id(expression);
                let expected = match self.result.expression_types_by_id.get(&id) {
                    Some(Type::Array { length, .. }) => Type::Array {
                        element: element.clone(),
                        length: *length,
                    },
                    _ => expected.clone(),
                };
                self.record_compatible_type(expression, &expected);
            }
            (Expr::Closure { parameters, .. }, _) => {
                if let Some((exp_params, exp_ret)) = self.expected_callable_signature(&expected) {
                    let id = self.expression_ids.id(expression);
                    let needs_param_refinement = parameters.iter().enumerate().any(|(i, p)| {
                        p.type_annotation.is_none()
                            && exp_params
                                .as_ref()
                                .and_then(|ps| ps.get(i))
                                .is_some_and(|t| is_known(t) && !matches!(t, Type::Variable(_)))
                            && self
                                .result
                                .binding_types
                                .get(&p.span)
                                .is_none_or(|cur| !cur.is_type_witness())
                    });
                    let needs_ret_refinement = exp_ret
                        .as_ref()
                        .is_some_and(|t| t.is_type_witness() && !matches!(t, Type::Variable(_)))
                        && matches!(
                            self.result.expression_types_by_id.get(&id),
                            Some(Type::Function { return_type, .. }) if !return_type.is_type_witness()
                        );
                    if needs_param_refinement || needs_ret_refinement {
                        self.infer_closure(expression, Some(&expected));
                    }
                }
            }
            (Expr::Block(block), _) => {
                self.apply_expected_block_tail(block, &expected);
                match block.statements.last() {
                    Some(Stmt::Expr {
                        expression: tail,
                        terminated: false,
                    }) => {
                        let tail_type = self.result.expression_types_by_id
                            [&self.expression_ids.id(tail)]
                            .clone();
                        self.result
                            .expression_types_by_id
                            .insert(self.expression_ids.id(expression), tail_type);
                    }
                    Some(Stmt::Loop { .. }) => {
                        self.record_compatible_type(expression, &expected);
                    }
                    _ => {}
                }
            }
            (
                Expr::If {
                    then_branch,
                    else_branch,
                    ..
                }
                | Expr::IfLet {
                    then_branch,
                    else_branch,
                    ..
                },
                _,
            ) => {
                self.apply_expected_block_tail(then_branch, &expected);
                if let Some(else_branch) = else_branch {
                    self.apply_expected_type(else_branch, &expected);
                }
                self.record_compatible_type(expression, &expected);
            }
            (Expr::Match { arms, .. }, _) => {
                for arm in arms {
                    self.apply_expected_type(&arm.expression, &expected);
                }
                self.record_compatible_type(expression, &expected);
            }
            _ => {}
        }
    }

    fn native_self_factory_matches(&self, callee: &Expr, expected: &Type) -> bool {
        let (segments, arguments) = match callee {
            Expr::Path { segments, .. } => (segments, &[][..]),
            Expr::GenericPath {
                segments,
                arguments,
                ..
            } => (segments, arguments.as_slice()),
            _ => return false,
        };
        let Some(method) = segments.last() else {
            return false;
        };
        let Some(owner) = self.associated_owner(segments, arguments) else {
            return false;
        };
        if let Type::Named { name, .. } = &owner
            && self.declaration_types.is_declared_type(name)
        {
            return false;
        }
        crate::standard_library::builtin_owner_name(&owner)
            .and_then(|name| {
                crate::standard_library::empty_native_self_factory_symbol(name, method)
            })
            .is_some_and(|symbol| {
                crate::standard_library::empty_native_self_factory_result_matches(symbol, expected)
            })
    }

    pub(super) fn record_implicit_reborrow(&mut self, expression: &Expr, expected: &Type) {
        let Type::Reference {
            mutable: expected_mut,
            ..
        } = expected
        else {
            return;
        };
        if matches!(
            expression,
            Expr::Borrow { .. } | Expr::Block(_) | Expr::If { .. } | Expr::Match { .. }
        ) {
            return;
        }
        let id = self.expression_ids.id(expression);
        let Some(actual) = self.result.expression_types_by_id.get(&id).cloned() else {
            return;
        };
        let actual = self.resolve_type(&actual);
        if matches!(actual, Type::Reference { mutable: true, .. }) {
            self.result.implicit_reborrows.insert(id, *expected_mut);
        }
    }

    fn record_compatible_type(&mut self, expression: &Expr, expected: &Type) {
        if !is_known(expected) {
            return;
        }
        let id = self.expression_ids.id(expression);
        let Some(actual) = self.result.expression_types_by_id.get(&id).cloned() else {
            return;
        };
        if let Some(merged) = self.merge_inferred_types(expected, &actual) {
            let retained = if expected.is_type_witness() {
                expected.clone()
            } else {
                merged
            };
            self.result.expression_types_by_id.insert(id, retained);
        }
    }

    pub(super) fn apply_expected_block_tail(&mut self, block: &Block, expected: &Type) {
        match block.statements.last() {
            Some(Stmt::Expr {
                expression,
                terminated: false,
            }) => self.apply_expected_type(expression, expected),
            Some(Stmt::Loop { body, .. }) => {
                returns::visit_loop_breaks(body, &mut |value| {
                    self.apply_expected_type(value, expected);
                });
            }
            _ => {}
        }
    }

    pub(super) fn apply_expected_returns(&mut self, block: &Block, expected: &Type) {
        returns::visit_block(block, &mut |value| {
            self.apply_expected_type(value, expected)
        });
    }

    pub(super) fn apply_function_return_type(&mut self, block: &Block, expected: &Type) {
        self.apply_expected_block_tail(block, expected);
        self.apply_expected_returns(block, expected);
        if let Type::Result(_, error_type) = expected {
            returns::visit_try_operands(block, &mut |operand| {
                let id = self.expression_ids.id(operand);
                if let Some(Type::Result(ok, existing_err)) =
                    self.result.expression_types_by_id.get(&id).cloned()
                {
                    let resolved_err = self.resolve_numeric_type(&existing_err, false);
                    if !is_known(&resolved_err)
                        || matches!(
                            resolved_err,
                            Type::IntegerInference(_) | Type::FloatInference(_)
                        )
                        || self
                            .merge_inferred_types(&resolved_err, error_type)
                            .is_some()
                    {
                        self.apply_expected_type(operand, &Type::Result(ok, error_type.clone()));
                    }
                }
            });
        }
    }
}
