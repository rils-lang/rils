use super::*;

impl Checker<'_> {
    /// Visit the inputs of a path once, without moving its intermediate fields.
    /// A computed owner may consume values or carry a reference into the result.
    pub(super) fn projection_inputs(&mut self, expression: &Expr) -> ExpressionValue {
        match expression {
            Expr::Member { object, .. } => self.projection_inputs(object),
            Expr::Index { object, index, .. } => {
                let owner = self.projection_inputs(object);
                let index = self.expression(index);
                self.discard(index);
                owner
            }
            Expr::Unary {
                operator: UnaryOp::Dereference,
                operand,
                ..
            } => self.projection_inputs(operand),
            Expr::Variable { .. } | Expr::Path { .. } => ExpressionValue::default(),
            root => self.expression(root),
        }
    }

    fn projected_value(&mut self, expression: &Expr) -> ExpressionValue {
        let owner = self.projection_inputs(expression);
        if self
            .expression_types
            .get(expression)
            .is_some_and(Type::contains_reference)
        {
            owner
        } else {
            self.discard(owner);
            self.typed_value(expression)
        }
    }
    fn comparison_operand(&mut self, expression: &Expr) -> ExpressionValue {
        if place_root(expression).is_none() && self.data_place(expression).is_none() {
            return self.expression(expression);
        }
        self.comparison_indices(expression);
        self.borrow_place(expression, false, expression.span())
    }

    pub(super) fn comparison_indices(&mut self, expression: &Expr) {
        match expression {
            Expr::Index { object, index, .. } => {
                self.comparison_indices(object);
                let value = self.expression(index);
                self.discard(value);
            }
            Expr::Member { object, .. } => self.comparison_indices(object),
            Expr::Unary {
                operator: UnaryOp::Dereference,
                operand,
                ..
            } => self.comparison_indices(operand),
            _ => {}
        }
    }

    pub(super) fn expression(&mut self, expression: &Expr) -> ExpressionValue {
        match expression {
            Expr::Path { .. } => {
                self.check_data_move(expression);
                self.typed_value(expression)
            }
            Expr::Literal { .. } | Expr::GenericPath { .. } | Expr::QualifiedPath { .. } => {
                self.typed_value(expression)
            }
            Expr::Variable { name, .. } => self.take_variable(name, expression),
            Expr::Member { object, name, span }
                if matches!(
                    self.expression_types.get(expression),
                    Some(Type::Function { .. })
                ) =>
            {
                match self.receiver_mode(self.expression_types.get(object), name, None) {
                    Some(ReceiverMode::Owned) => self.expression(object),
                    Some(ReceiverMode::Shared | ReceiverMode::Mutable) => {
                        self.diagnostic(
                            "bound method values cannot capture a local reference",
                            *span,
                        );
                        ExpressionValue::default()
                    }
                    None => self.projected_value(expression),
                }
            }
            Expr::Member { .. } => {
                self.check_shared_reference_extraction(expression);
                self.read_place(expression);
                if let Some(ty) = self.expression_types.get(expression)
                    && !self.is_copy(ty)
                {
                    self.move_place(expression);
                }
                self.projected_value(expression)
            }
            Expr::Index { object, .. } => {
                self.check_shared_reference_extraction(expression);
                self.read_place(object);
                if let Some(ty) = self.expression_types.get(expression)
                    && !self.is_copy(ty)
                {
                    self.diagnostic(
                        "cannot move a non-Copy value out through indexing",
                        expression.span(),
                    );
                }
                self.projected_value(expression)
            }
            Expr::Tuple { elements, .. } | Expr::Array { elements, .. } => {
                let mut values = elements
                    .iter()
                    .map(|element| self.expression(element))
                    .collect::<Vec<_>>();
                if let Expr::Array {
                    repeat: Some(repeat),
                    ..
                } = expression
                {
                    let repeat = self.expression(repeat);
                    self.discard(repeat);
                }
                let reference_region = values
                    .iter()
                    .filter_map(|value| value.reference_region)
                    .reduce(|a, b| self.shorter_region(a, b));
                let borrows = values.drain(..).flat_map(|value| value.borrows).collect();
                ExpressionValue {
                    reference_region,
                    borrows,
                }
            }
            Expr::Try { operand, .. } => {
                let value = self.expression(operand);
                if value.contains_reference() {
                    value
                } else {
                    self.discard(value);
                    self.typed_value(expression)
                }
            }
            Expr::RecordLiteral { fields, .. } => {
                let values = fields
                    .iter()
                    .map(|field| self.expression(&field.value))
                    .collect::<Vec<_>>();
                let reference_region = values
                    .iter()
                    .filter_map(|value| value.reference_region)
                    .reduce(|a, b| self.shorter_region(a, b));
                let borrows = values.into_iter().flat_map(|value| value.borrows).collect();
                ExpressionValue {
                    reference_region,
                    borrows,
                }
            }
            Expr::Assign {
                target,
                value,
                span,
            } => {
                let value = self.expression(value);
                self.assign_place(target, value.reference_region, *span);
                if value.contains_reference() {
                    self.retain(value.borrows);
                } else {
                    self.discard(value);
                }
                ExpressionValue::default()
            }
            Expr::Borrow {
                mutable,
                target,
                span,
            } => self.borrow_place(target, *mutable, *span),
            Expr::Unary {
                operator,
                operand,
                span,
            } => {
                if *operator == UnaryOp::Dereference {
                    self.check_shared_reference_extraction(expression);
                }
                let value = if *operator == UnaryOp::Dereference && place_root(operand).is_some() {
                    // Intermediate dereferences are places, not extracted values.
                    self.comparison_indices(operand);
                    self.read_place(operand);
                    ExpressionValue::default()
                } else {
                    self.expression(operand)
                };
                if *operator == UnaryOp::Dereference
                    && let Some(Type::Reference { inner, .. }) = self.expression_types.get(operand)
                    && !self.is_copy(inner)
                {
                    self.diagnostic("cannot move a non-Copy value out of a reference", *span);
                }
                self.discard(value);
                self.typed_value(expression)
            }
            Expr::Cast { operand, .. } => {
                let value = self.expression(operand);
                self.discard(value);
                self.typed_value(expression)
            }
            Expr::Binary {
                left,
                operator:
                    BinaryOp::Equal
                    | BinaryOp::NotEqual
                    | BinaryOp::Less
                    | BinaryOp::LessEqual
                    | BinaryOp::Greater
                    | BinaryOp::GreaterEqual,
                right,
                ..
            } => {
                let left = self.comparison_operand(left);
                let right = self.comparison_operand(right);
                self.discard(left);
                self.discard(right);
                self.typed_value(expression)
            }
            Expr::Binary { left, right, .. }
            | Expr::Logical { left, right, .. }
            | Expr::Range {
                start: left,
                end: right,
                ..
            } => {
                let left = self.expression(left);
                let right = self.expression(right);
                self.discard(left);
                self.discard(right);
                self.typed_value(expression)
            }
            Expr::Call {
                callee,
                arguments,
                span: _,
            } => {
                self.check_shared_clone(expression, callee, arguments);
                if let Some(format_index) = callee_name(callee)
                    .and_then(rils_builtins::macro_function)
                    .and_then(|item| item.entry)
                    .and_then(|entry| entry.format)
                {
                    let callee = self.expression(callee);
                    self.discard(callee);
                    for (index, argument) in arguments.iter().enumerate() {
                        if index > format_index && place_key(argument).is_some() {
                            let value = self.borrow_place(argument, false, argument.span());
                            self.discard(value);
                        } else {
                            let value = self.expression(argument);
                            self.discard(value);
                        }
                    }
                    return self.typed_value(expression);
                }
                let receiver = if self.repeatable_callee(callee) {
                    self.read_place(callee);
                    None
                } else if let Expr::Member { object, name, .. } = callee.as_ref() {
                    self.receiver_effect(object, name, arguments)
                } else {
                    let callee = self.expression(callee);
                    self.discard(callee);
                    None
                };
                let values = arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Vec<_>>();
                let result_type = self.expression_types.get(expression);
                let result_region =
                    result_type
                        .filter(|ty| ty.contains_reference())
                        .and_then(|_| {
                            values
                                .iter()
                                .filter_map(|value| value.reference_region)
                                .chain(receiver.as_ref().and_then(|value| value.reference_region))
                                .reduce(|a, b| self.shorter_region(a, b))
                        });
                let result_borrows = values
                    .iter()
                    .flat_map(|value| value.borrows.clone())
                    .chain(
                        receiver
                            .as_ref()
                            .into_iter()
                            .flat_map(|value| value.borrows.clone()),
                    )
                    .collect::<Vec<_>>();
                if result_region.is_none() {
                    for value in values {
                        self.discard(value);
                    }
                }
                if result_region.is_none()
                    && let Some(receiver) = receiver
                {
                    self.discard(receiver);
                }
                let mut result = self.typed_value(expression);
                if result_type.is_some_and(Type::contains_reference) {
                    result.reference_region = result_region;
                    result.borrows = result_borrows;
                }
                result
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                let condition = self.expression(condition);
                self.discard(condition);
                let base = self.snapshot();
                let then_value = self.block(then_branch);
                let then_state = self.snapshot();
                self.restore(base.clone());
                let else_value = else_branch
                    .as_deref()
                    .map(|branch| self.expression(branch))
                    .unwrap_or_default();
                let else_state = self.snapshot();
                self.restore(base);
                self.merge_moved(&[then_state.clone(), else_state.clone()]);
                self.merge_captured_scopes(&[then_state.clone(), else_state.clone()]);
                self.merge_active_borrows(&[then_state, else_state]);
                let mut borrows = then_value.borrows;
                borrows.extend(else_value.borrows);
                borrows.dedup_by(|left, right| {
                    left.root == right.root
                        && left.interior == right.interior
                        && left.region == right.region
                });
                ExpressionValue {
                    reference_region: [then_value.reference_region, else_value.reference_region]
                        .into_iter()
                        .flatten()
                        .reduce(|a, b| self.shorter_region(a, b)),
                    borrows,
                }
            }
            Expr::Match { value, arms, .. } => {
                let value = self.expression(value);
                let pattern_region = value.reference_region;
                self.discard(value);
                let base = self.snapshot();
                let mut reference_region = None;
                let mut borrows = Vec::new();
                let mut states = Vec::new();
                for arm in arms {
                    self.restore(base.clone());
                    self.push_scope();
                    self.pattern(self.expression_types.arm_pattern(arm), pattern_region);
                    let value = self.expression(&arm.expression);
                    reference_region = match (reference_region, value.reference_region) {
                        (None, region) | (region, None) => region,
                        (Some(a), Some(b)) => Some(self.shorter_region(a, b)),
                    };
                    if value.contains_reference() {
                        borrows.extend(value.borrows);
                    } else {
                        self.discard(value);
                    }
                    self.pop_scope();
                    states.push(self.snapshot());
                }
                self.restore(base);
                self.merge_moved(&states);
                self.merge_captured_scopes(&states);
                self.merge_active_borrows(&states);
                borrows.dedup_by(|left, right| {
                    left.root == right.root
                        && left.interior == right.interior
                        && left.region == right.region
                });
                ExpressionValue {
                    reference_region,
                    borrows,
                }
            }
            Expr::Block(block) => self.block(block),
        }
    }
}
