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
            .is_some_and(|ty| ty.contains_reference() || may_carry_borrow(ty))
        {
            // Also propagate loans from the root binding if the projected place came from
            // a local container/tuple/struct holding references.
            let mut result = owner;
            if let Some((root, _)) = place_root(expression)
                && let Some(binding) = self.lookup(&root).cloned()
                && !binding.loans.is_empty()
            {
                extend_unique_loans(&mut result.loans, binding.loans.clone());
                self.push_in_flight(&binding.loans);
                if result.reference_region.is_none() {
                    result.reference_region = binding.reference_region;
                }
            }
            result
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
        self.borrow_place(expression, false, expression.span(), Some(expression))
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
        if let Some(mutable) = self.expression_types.implicit_reborrow(expression)
            && (place_root(expression).is_some() || self.data_place(expression).is_some())
        {
            return self.implicit_reborrow_place(expression, mutable);
        }
        self.expression_raw(expression)
    }

    pub(super) fn expression_raw(&mut self, expression: &Expr) -> ExpressionValue {
        match expression {
            Expr::Path { .. } => {
                self.check_data_move(expression);
                if let Some(path) = self.place_path(expression) {
                    self.check_access(&path, AccessKind::Read, Some(expression), expression.span());
                }
                self.typed_value(expression)
            }
            Expr::Literal { .. } | Expr::GenericPath { .. } | Expr::QualifiedPath { .. } => {
                self.typed_value(expression)
            }
            Expr::Variable { name, .. } => self.take_variable(name, expression),
            Expr::Member {
                object, name, span, ..
            } if matches!(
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
                if let Some(path) = self.place_path(expression) {
                    self.check_access(&path, AccessKind::Read, Some(expression), expression.span());
                }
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
                let mut loans = Vec::new();
                for value in values.drain(..) {
                    loans.extend(value.loans);
                }
                ExpressionValue {
                    reference_region,
                    loans,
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
                let mut loans = Vec::new();
                for value in values {
                    loans.extend(value.loans);
                }
                ExpressionValue {
                    reference_region,
                    loans,
                }
            }
            Expr::Assign {
                target,
                value,
                span,
            } => {
                let value = self.expression(value);
                let new_loans = value.loans.clone();
                self.remove_in_flight(&value.loans);
                self.assign_place(target, value.reference_region, new_loans, *span);
                ExpressionValue::default()
            }
            Expr::Borrow {
                mutable,
                target,
                span,
            } => self.borrow_place(target, *mutable, *span, Some(expression)),
            Expr::Unary {
                operator,
                operand,
                span,
            } => {
                if *operator == UnaryOp::Dereference {
                    self.check_shared_reference_extraction(expression);
                }
                let value = if *operator == UnaryOp::Dereference && place_root(operand).is_some() {
                    self.comparison_indices(operand);
                    self.read_moved_only(operand);
                    if let Some(path) = self.place_path(expression) {
                        self.check_access(&path, AccessKind::Read, Some(expression), *span);
                    }
                    ExpressionValue::default()
                } else {
                    self.expression(operand)
                };
                if *operator == UnaryOp::Dereference
                    && let Some(operand_ty) = self.expression_types.get(operand)
                {
                    let resolved = self.declaration_types.resolve(
                        &operand_ty.substitute(&self.generic_assumptions),
                        &self.module_path,
                    );
                    let inner = match resolved {
                        Type::Reference { inner, .. } => Some(*inner),
                        other => self.declaration_types.deref_target(&other),
                    };
                    if let Some(inner) = inner
                        && !self.is_copy(&inner)
                    {
                        self.diagnostic("cannot move a non-Copy value out of a reference", *span);
                    }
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
                span,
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
                            let value =
                                self.borrow_place(argument, false, argument.span(), Some(argument));
                            self.discard(value);
                        } else {
                            let value = self.expression(argument);
                            self.discard(value);
                        }
                    }
                    return self.typed_value(expression);
                }
                let mut receiver_root_container: Option<(String, bool)> = None;
                let receiver = if self.repeatable_callee(callee) {
                    self.read_place(callee);
                    None
                } else if let Expr::Member { object, name, .. } = callee.as_ref()
                    && name.parse::<usize>().is_err()
                    && !self.expression_types.get(object).is_some_and(|ty| {
                        let resolved = self
                            .declaration_types
                            .resolve(&ty.substitute(&self.generic_assumptions), &self.module_path);
                        self.declaration_types.has_field(&resolved, name)
                    })
                {
                    if let Some((root, _)) = place_root(object)
                        && let Some(binding) = self.lookup(&root)
                        && {
                            let receiver_ty =
                                self.expression_types.get(object).unwrap_or(&binding.ty);
                            let target_ty = match receiver_ty {
                                Type::Reference { inner, .. } => inner.as_ref(),
                                other => other,
                            };
                            target_ty.contains_reference() || may_carry_borrow(target_ty)
                        }
                        && self.receiver_mode(
                            self.expression_types.get(object),
                            name,
                            Some(arguments),
                        ) == Some(ReceiverMode::Mutable)
                    {
                        receiver_root_container = Some((root, true));
                    }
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
                // If mutating a reference-holding container (e.g. `refs.push(&mut s)` or
                // `opt.replace(&mut s)`), transfer argument loans into the receiver binding.
                if let Some((root, _)) = receiver_root_container {
                    let scope_idx = self.binding_scope(&root);
                    let mut arg_loans = Vec::new();
                    let mut arg_region = None;
                    for value in &values {
                        if value.contains_reference() {
                            arg_loans.extend_from_slice(&value.loans);
                            arg_region = match (arg_region, value.reference_region) {
                                (None, r) | (r, None) => r,
                                (Some(a), Some(b)) => Some(self.shorter_region(a, b)),
                            };
                        }
                    }
                    if let Some(source) = arg_region
                        && scope_idx.is_some_and(|idx| {
                            !self.regions.outlives(source, self.scopes[idx].region)
                        })
                    {
                        self.diagnostic("reference cannot escape its local scope", *span);
                    }
                    if !arg_loans.is_empty() || arg_region.is_some() {
                        let current_region = self
                            .lookup(&root)
                            .and_then(|binding| binding.reference_region);
                        let merged_region = match (current_region, arg_region) {
                            (None, r) | (r, None) => r,
                            (Some(a), Some(b)) => Some(self.shorter_region(a, b)),
                        };
                        if let Some(binding) = self.lookup_mut(&root) {
                            extend_unique_loans(&mut binding.loans, arg_loans);
                            binding.reference_region = merged_region;
                        }
                    }
                }
                let call_method_name = match callee.as_ref() {
                    Expr::Member { name, .. } => Some(name.as_str()),
                    Expr::QualifiedPath { member, .. } => Some(member.as_str()),
                    _ => callee_name(callee),
                };
                let is_container_extract = matches!(
                    call_method_name,
                    Some(
                        "next"
                            | "nth"
                            | "find"
                            | "find_map"
                            | "last"
                            | "take"
                            | "replace"
                            | "pop"
                            | "remove"
                            | "swap_remove"
                            | "pop_front"
                            | "pop_back"
                            | "pop_first"
                            | "pop_last"
                    )
                );
                let is_shared_value_extract = matches!(
                    call_method_name,
                    Some(
                        "clone"
                            | "get_cloned"
                            | "first_key_cloned"
                            | "last_key_cloned"
                            | "first_cloned"
                            | "last_cloned"
                            | "front_cloned"
                            | "back_cloned"
                            | "peek_cloned"
                            | "keys_cloned"
                            | "values_cloned"
                    )
                );
                let borrows_from_receiver_only = match callee.as_ref() {
                    Expr::Member { object, name, .. } => self
                        .expression_types
                        .get(object)
                        .and_then(|ty| {
                            let (target, _) =
                                self.declaration_types.resolve_member_target(ty, name);
                            crate::standard_library::builtin_member_for_type(&target, name)
                        })
                        .is_some_and(|member| member.borrows_from_receiver_only),
                    Expr::Path { segments, .. } | Expr::GenericPath { segments, .. }
                        if segments.len() >= 2 =>
                    {
                        let member_name = segments.last().map(String::as_str).unwrap_or("");
                        let owner = segments[..segments.len() - 1].join("::");
                        arguments
                            .first()
                            .and_then(|arg| self.expression_types.get(arg))
                            .and_then(|ty| {
                                let (target, _) = self
                                    .declaration_types
                                    .resolve_member_target(ty, member_name);
                                crate::standard_library::builtin_member_for_type(
                                    &target,
                                    member_name,
                                )
                            })
                            .or_else(|| rils_builtins::builtin_member(&owner, member_name))
                            .is_some_and(|member| member.borrows_from_receiver_only)
                    }
                    _ => false,
                };
                let receiver_is_str_ref = match callee.as_ref() {
                    Expr::Member { object, .. } => {
                        self.expression_types.get(object) == Some(&Type::str_ref())
                    }
                    _ => false,
                };
                let receiver_is_shared_slice_ref = match callee.as_ref() {
                    Expr::Member { object, .. } => matches!(
                        self.expression_types.get(object),
                        Some(Type::Reference {
                            mutable: false,
                            inner,
                        }) if matches!(inner.as_ref(), Type::Slice(_))
                    ),
                    _ => false,
                };
                let result_type = self.expression_types.get(expression);
                let result_has_ref = borrows_from_receiver_only
                    || result_type.is_some_and(is_early_droppable_ref_type)
                    || (result_type.is_some_and(may_carry_borrow)
                        && (receiver
                            .as_ref()
                            .is_some_and(|r| r.contains_reference() || !r.loans.is_empty())
                            || values
                                .iter()
                                .any(|v| v.contains_reference() || !v.loans.is_empty())));
                let mut result_loans = Vec::new();
                let mut discarded_loans = Vec::new();
                let mut result_region: Option<RegionId> = None;
                let merge_region =
                    |this: &Self, region: Option<RegionId>, dst: &mut Option<RegionId>| {
                        if let Some(r) = region {
                            *dst = Some(match *dst {
                                None => r,
                                Some(existing) => this.shorter_region(existing, r),
                            });
                        }
                    };
                if result_has_ref {
                    if borrows_from_receiver_only && receiver.is_some() {
                        for value in values {
                            self.discard(value);
                        }
                    } else if borrows_from_receiver_only {
                        let mut iter = values.into_iter();
                        if let Some(first) = iter.next() {
                            result_loans.extend_from_slice(&first.loans);
                            merge_region(self, first.reference_region, &mut result_region);
                            for value in iter {
                                self.discard(value);
                            }
                        }
                    } else {
                        for (index, value) in values.iter().enumerate() {
                            // UFCS `Iterator::next(&mut cursor)` / `Option::take(&mut opt)` borrows
                            // the receiver mutably only for the duration of the call; yielded/extracted
                            // references inherit the receiver's upstream loans, not `&mut receiver`.
                            if is_container_extract
                                && index == 0
                                && receiver.is_none()
                                && !value.loans.is_empty()
                                && self.loans[value.loans[0].0 as usize].mutable
                                && matches!(&arguments[0], Expr::Borrow { mutable: true, .. })
                            {
                                discarded_loans.push(value.loans[0]);
                                result_loans.extend_from_slice(&value.loans[1..]);
                                if let Expr::Borrow { target, .. } = &arguments[0]
                                    && let Some((root, _)) = place_root(target)
                                    && let Some(binding) = self.lookup(&root)
                                {
                                    merge_region(
                                        self,
                                        binding.reference_region,
                                        &mut result_region,
                                    );
                                } else {
                                    merge_region(self, value.reference_region, &mut result_region);
                                }
                            } else if is_shared_value_extract
                                && index == 0
                                && receiver.is_none()
                                && !value.loans.is_empty()
                                && !self.loans[value.loans[0].0 as usize].mutable
                                && matches!(&arguments[0], Expr::Borrow { mutable: false, .. })
                            {
                                // UFCS `Clone::clone(&x)` / `Vec::get_cloned(&v, i)` borrows `x`
                                // only for the duration of the call; cloned references inherit
                                // `x`'s upstream region/loans (None for static `&str`), not `&x`.
                                discarded_loans.push(value.loans[0]);
                                result_loans.extend_from_slice(&value.loans[1..]);
                                if let Expr::Borrow { target, .. } = &arguments[0]
                                    && let Some((root, _)) = place_root(target)
                                    && let Some(binding) = self.lookup(&root)
                                {
                                    merge_region(
                                        self,
                                        binding.reference_region,
                                        &mut result_region,
                                    );
                                } else {
                                    merge_region(self, value.reference_region, &mut result_region);
                                }
                            } else {
                                result_loans.extend_from_slice(&value.loans);
                                merge_region(self, value.reference_region, &mut result_region);
                            }
                        }
                    }
                    if let Some(ref recv) = receiver {
                        let receiver_is_mut_borrow = matches!(
                            callee.as_ref(),
                            Expr::Member { object, name, .. }
                                if self.receiver_mode(
                                    self.expression_types.get(object),
                                    name,
                                    Some(arguments),
                                ) == Some(ReceiverMode::Mutable)
                        );
                        if is_container_extract
                            && receiver_is_mut_borrow
                            && !recv.loans.is_empty()
                            && self.loans[recv.loans[0].0 as usize].mutable
                        {
                            discarded_loans.push(recv.loans[0]);
                            result_loans.extend_from_slice(&recv.loans[1..]);
                            if let Expr::Member { object, .. } = callee.as_ref()
                                && let Some((root, _)) = place_root(object)
                                && let Some(binding) = self.lookup(&root)
                            {
                                merge_region(self, binding.reference_region, &mut result_region);
                            } else {
                                merge_region(self, recv.reference_region, &mut result_region);
                            }
                        } else if (is_shared_value_extract
                            || (borrows_from_receiver_only && receiver_is_str_ref)
                            || receiver_is_shared_slice_ref)
                            && !recv.loans.is_empty()
                            && !self.loans[recv.loans[0].0 as usize].mutable
                            && let Expr::Member { object, .. } = callee.as_ref()
                            && let Some((root, _)) = place_root(object)
                        {
                            // Shared extraction (`x.clone()`, `v.get_cloned(i)`) or slicing an
                            // existing `&str` (`s.trim()`, `s.chars()`) borrows the local binding
                            // only for the call; the result inherits the binding's upstream
                            // region/loans.
                            discarded_loans.push(recv.loans[0]);
                            result_loans.extend_from_slice(&recv.loans[1..]);
                            if let Some(binding) = self.lookup(&root) {
                                merge_region(self, binding.reference_region, &mut result_region);
                            }
                        } else {
                            result_loans.extend_from_slice(&recv.loans);
                            merge_region(self, recv.reference_region, &mut result_region);
                        }
                    }
                    if !discarded_loans.is_empty() {
                        self.remove_in_flight(&discarded_loans);
                    }
                } else {
                    for value in values {
                        self.discard(value);
                    }
                    if let Some(receiver) = receiver {
                        self.discard(receiver);
                    }
                }
                ExpressionValue {
                    reference_region: result_region,
                    loans: result_loans,
                }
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
                self.merge_binding_loans(&[then_state.clone(), else_state.clone()]);
                self.merge_captured_scopes(&[then_state, else_state]);
                let mut loans = then_value.loans;
                extend_unique_loans(&mut loans, else_value.loans);
                self.push_in_flight(&loans);
                ExpressionValue {
                    reference_region: [then_value.reference_region, else_value.reference_region]
                        .into_iter()
                        .flatten()
                        .reduce(|a, b| self.shorter_region(a, b)),
                    loans,
                }
            }
            Expr::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
                ..
            } => {
                let scrutinee = self.expression(value);
                let pattern_region = scrutinee.reference_region;
                let scrutinee_loans = scrutinee.loans.clone();
                let base = self.snapshot();

                self.push_scope();
                let resolved_pattern = self.expression_types.pattern(pattern);
                self.pattern(resolved_pattern, pattern_region, &scrutinee_loans);
                if self
                    .scopes
                    .last()
                    .is_some_and(|scope| scope.bindings.is_empty())
                {
                    self.remove_in_flight(&scrutinee_loans);
                }
                let then_value = self.block(then_branch);
                let then_region = then_value.reference_region;
                let then_loans = if then_value.contains_reference() {
                    let loans = then_value.loans.clone();
                    self.remove_in_flight(&then_value.loans);
                    loans
                } else {
                    self.discard(then_value);
                    Vec::new()
                };
                self.pop_scope();
                let then_state = self.snapshot();

                self.restore(base.clone());
                self.remove_in_flight(&scrutinee_loans);
                let else_value = else_branch
                    .as_deref()
                    .map(|branch| self.expression(branch))
                    .unwrap_or_default();
                let else_region = else_value.reference_region;
                let else_loans = if else_value.contains_reference() {
                    let loans = else_value.loans.clone();
                    self.remove_in_flight(&else_value.loans);
                    loans
                } else {
                    self.discard(else_value);
                    Vec::new()
                };
                let else_state = self.snapshot();

                self.restore(base);
                self.merge_moved(&[then_state.clone(), else_state.clone()]);
                self.merge_binding_loans(&[then_state.clone(), else_state.clone()]);
                self.merge_captured_scopes(&[then_state, else_state]);
                self.discard(scrutinee);
                let mut loans = then_loans;
                extend_unique_loans(&mut loans, else_loans);
                self.push_in_flight(&loans);
                ExpressionValue {
                    reference_region: [then_region, else_region]
                        .into_iter()
                        .flatten()
                        .reduce(|a, b| self.shorter_region(a, b)),
                    loans,
                }
            }
            Expr::Match { value, arms, .. } => {
                let scrutinee = self.expression(value);
                let pattern_region = scrutinee.reference_region;
                let scrutinee_loans = scrutinee.loans.clone();
                // Keep scrutinee loans in flight across all arms (runtime drops scrutinee after match).
                let mut fallthrough = self.snapshot();
                let mut reference_region = None;
                let mut out_loans = Vec::new();
                let mut states = Vec::new();
                for arm in arms {
                    self.restore(fallthrough.clone());
                    self.push_scope();
                    self.pattern(
                        self.expression_types.arm_pattern(arm),
                        pattern_region,
                        &scrutinee_loans,
                    );
                    if self
                        .scopes
                        .last()
                        .is_some_and(|scope| scope.bindings.is_empty())
                    {
                        self.remove_in_flight(&scrutinee_loans);
                    }
                    if let Some(guard) = &arm.guard {
                        if let Some(scope) = self.scopes.last_mut() {
                            for binding in scope.bindings.values_mut() {
                                binding.guard_read_only = true;
                            }
                        }
                        let guard_val = self.expression(guard);
                        self.discard(guard_val);
                        if let Some(scope) = self.scopes.last_mut() {
                            for binding in scope.bindings.values_mut() {
                                binding.guard_read_only = false;
                            }
                        }
                        // If a guard evaluates to false, outer moves/loans from the guard
                        // carry into subsequent arms.
                        let arm_state = self.snapshot();
                        self.pop_scope();
                        fallthrough = self.snapshot();
                        self.restore(arm_state);
                    }
                    let arm_val = self.expression(&arm.expression);
                    reference_region = match (reference_region, arm_val.reference_region) {
                        (None, region) | (region, None) => region,
                        (Some(a), Some(b)) => Some(self.shorter_region(a, b)),
                    };
                    if arm_val.contains_reference() {
                        extend_unique_loans(&mut out_loans, arm_val.loans.clone());
                        self.remove_in_flight(&arm_val.loans);
                    } else {
                        self.discard(arm_val);
                    }
                    self.pop_scope();
                    states.push(self.snapshot());
                }
                self.restore(fallthrough);
                self.merge_moved(&states);
                self.merge_binding_loans(&states);
                self.merge_captured_scopes(&states);
                self.discard(scrutinee);
                self.push_in_flight(&out_loans);
                ExpressionValue {
                    reference_region,
                    loans: out_loans,
                }
            }
            Expr::Closure {
                is_move,
                parameters,
                body,
                span,
                ..
            } => {
                let mut captured: Vec<_> = self
                    .liveness
                    .nested_captures
                    .get(&body.span)
                    .into_iter()
                    .flat_map(|set| set.iter().cloned())
                    .collect();
                captured.sort_by(|a, b| a.0.start.cmp(&b.0.start).then_with(|| a.1.cmp(&b.1)));
                let mut moved_by_closure = Vec::new();
                for (cap_span, cap_name) in &captured {
                    let found = self.scopes.iter().rev().find_map(|scope| {
                        scope
                            .all_bindings()
                            .find(|(name, binding)| *name == cap_name && binding.span == *cap_span)
                            .map(|(_, binding)| binding.clone())
                    });
                    let Some(binding) = found else {
                        continue;
                    };
                    if binding.module_data || binding.constructor {
                        continue;
                    }
                    if binding.reference_region.is_some() {
                        self.diagnostic(
                            format!("closures cannot capture local reference `{cap_name}`"),
                            *span,
                        );
                    }
                    if binding.moved || !binding.moved_places.is_empty() {
                        self.diagnostic(format!("cannot capture moved value `{cap_name}`"), *span);
                    }
                    let path = PlacePath::local(*cap_span, cap_name.clone());
                    if *is_move {
                        self.check_access(&path, AccessKind::Move, Some(expression), *span);
                        let cap_ty = self
                            .binding_types
                            .get(cap_span)
                            .unwrap_or(&binding.ty)
                            .clone();
                        if !self.is_copy(&cap_ty) {
                            moved_by_closure.push((*cap_span, cap_name.clone()));
                        }
                    } else {
                        self.check_access(&path, AccessKind::Read, Some(expression), *span);
                    }
                }
                self.function(
                    parameters
                        .iter()
                        .map(|parameter| (&parameter.name, parameter.span, parameter.mutable)),
                    body,
                );
                for (cap_span, cap_name) in moved_by_closure {
                    if let Some(binding) = self.scopes.iter_mut().rev().find_map(|scope| {
                        scope
                            .all_bindings_mut()
                            .find(|(name, binding)| *name == cap_name && binding.span == cap_span)
                            .map(|(_, binding)| binding)
                    }) {
                        binding.moved = true;
                        binding.moved_places.clear();
                    }
                }
                self.typed_value(expression)
            }
            Expr::Block(block) => self.block(block),
        }
    }
}
