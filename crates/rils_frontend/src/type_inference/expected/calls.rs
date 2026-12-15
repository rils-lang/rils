//! Propagate result constraints through declared generic function signatures.
use super::*;
use crate::type_inference::calls::map_type;

impl Inferencer<'_> {
    pub(super) fn apply_expected_call(
        &mut self,
        expression: &Expr,
        callee: &Expr,
        arguments: &[Expr],
        expected: &Type,
    ) {
        let callee_id = self.expression_ids.id(callee);
        let call_id = self.expression_ids.id(expression);
        if let Expr::Member {
            object,
            name,
            arguments: turbofish,
            ..
        } = callee
            && turbofish.is_empty()
            && matches!(name.as_str(), "into" | "try_into")
            && arguments.is_empty()
            && let Some(receiver) = self
                .result
                .expression_types_by_id
                .get(&self.expression_ids.id(object))
                .cloned()
        {
            let target = self
                .declaration_types
                .member_target(&receiver, name)
                .clone();
            let resolved_target = self.resolve_type(&target);
            let mut candidates = self.declaration_types.member_call_candidates_with_result(
                &target,
                name,
                &[],
                Some(expected),
            );
            if candidates.is_empty() && resolved_target != target {
                candidates = self.declaration_types.member_call_candidates_with_result(
                    &resolved_target,
                    name,
                    &[],
                    Some(expected),
                );
                if candidates.len() == 1 {
                    self.unify(&target, &resolved_target);
                }
            }
            if let [
                (
                    _,
                    Type::Function {
                        parameters: Some(params),
                        return_type,
                    },
                ),
            ] = candidates.as_slice()
            {
                let callee_fn = Type::function(
                    params.get(1..).unwrap_or(&[]).to_vec(),
                    (**return_type).clone(),
                );
                self.result
                    .expression_types_by_id
                    .insert(callee_id, callee_fn);
                self.unresolved.remove(&callee_id);
                self.result
                    .expression_types_by_id
                    .insert(call_id, (**return_type).clone());
                return;
            }
            if expected.is_type_witness() {
                self.result
                    .expression_types_by_id
                    .insert(callee_id, Type::function(Vec::new(), expected.clone()));
                self.unresolved.remove(&callee_id);
                self.result
                    .expression_types_by_id
                    .insert(call_id, expected.clone());
                return;
            }
        }
        if self.is_receiverless_trait_path(callee) {
            let (segments, owner_arguments) = match callee {
                Expr::Path { segments, .. } => (segments, &[][..]),
                Expr::GenericPath {
                    segments,
                    owner_arguments,
                    ..
                } => (segments, owner_arguments.as_slice()),
                _ => unreachable!(),
            };
            if let Some((method, owner)) = segments.split_last() {
                let required_trait = self.declaration_types.resolve(
                    &Type::Named {
                        name: owner.join("::"),
                        arguments: owner_arguments
                            .iter()
                            .map(|ty| self.syntax_type(ty))
                            .collect(),
                    },
                    &self.module_path,
                );
                if let Type::Named {
                    name: trait_name, ..
                } = &required_trait
                {
                    let target = if matches!(
                        crate::standard_library::builtin_trait_name(trait_name),
                        Some("TryFrom" | "FromStr")
                    ) && let Type::Result(ok, _) = expected
                    {
                        ok.as_ref()
                    } else {
                        expected
                    };
                    if target.is_type_witness() {
                        let arg_types = arguments
                            .iter()
                            .filter_map(|arg| {
                                self.result
                                    .expression_types_by_id
                                    .get(&self.expression_ids.id(arg))
                                    .cloned()
                            })
                            .collect::<Vec<_>>();
                        if arg_types.len() == arguments.len() {
                            let filter = |list: Vec<(Type, Type, Type)>| {
                                list.into_iter()
                                    .filter(|(_, candidate_trait, _)| {
                                        matches!(candidate_trait, Type::Named { name, .. } if name == trait_name
                                            || crate::standard_library::builtin_trait_name(name).is_some_and(|l| {
                                                crate::standard_library::builtin_trait_name(trait_name) == Some(l)
                                            }))
                                    })
                                    .collect::<Vec<_>>()
                            };
                            let mut candidates =
                                filter(self.declaration_types.associated_trait_call_candidates(
                                    target,
                                    method,
                                    &arg_types,
                                    Some(expected),
                                ));
                            if candidates.is_empty() || candidates.len() > 1 {
                                let fixed_args = arg_types
                                    .iter()
                                    .map(|ty| self.resolve_type(ty))
                                    .collect::<Vec<_>>();
                                if fixed_args != arg_types {
                                    candidates = filter(
                                        self.declaration_types.associated_trait_call_candidates(
                                            target,
                                            method,
                                            &fixed_args,
                                            Some(expected),
                                        ),
                                    );
                                }
                            }
                            if let [(_, _, signature)] = candidates.as_slice()
                                && let Type::Function {
                                    parameters: Some(params),
                                    return_type,
                                } = signature
                            {
                                self.result
                                    .expression_types_by_id
                                    .insert(callee_id, signature.clone());
                                self.unresolved.remove(&callee_id);
                                for (param, argument) in params.iter().zip(arguments) {
                                    let allow_reborrow = matches!(param, Type::Reference { .. });
                                    self.apply_expected_type_mode(argument, param, allow_reborrow);
                                }
                                self.result
                                    .expression_types_by_id
                                    .insert(call_id, (**return_type).clone());
                                return;
                            }
                            if expected.is_type_witness() {
                                self.result
                                    .expression_types_by_id
                                    .insert(callee_id, Type::function(arg_types, expected.clone()));
                                self.unresolved.remove(&callee_id);
                                self.result
                                    .expression_types_by_id
                                    .insert(call_id, expected.clone());
                                return;
                            }
                        }
                    }
                }
            }
        }
        if matches!(callee, Expr::Path { .. } | Expr::GenericPath { .. })
            && !self.is_receiverless_trait_path(callee)
            && !matches!(
                self.result.expression_types_by_id.get(&callee_id),
                Some(Type::Function { .. })
            )
            && expected.is_type_witness()
        {
            let arg_types = arguments
                .iter()
                .filter_map(|arg| {
                    self.result
                        .expression_types_by_id
                        .get(&self.expression_ids.id(arg))
                        .cloned()
                })
                .collect::<Vec<_>>();
            if arg_types.len() == arguments.len()
                && let Some(signature) =
                    self.associated_trait_call_type_with_result(callee, &arg_types, Some(expected))
                && let Type::Function {
                    parameters: Some(params),
                    return_type,
                } = &signature
            {
                self.result
                    .expression_types_by_id
                    .insert(callee_id, signature.clone());
                self.unresolved.remove(&callee_id);
                for (param, argument) in params.iter().zip(arguments) {
                    let allow_reborrow = matches!(param, Type::Reference { .. });
                    self.apply_expected_type_mode(argument, param, allow_reborrow);
                }
                self.result
                    .expression_types_by_id
                    .insert(call_id, (**return_type).clone());
                return;
            }
        }
        if let Expr::Member { object, name, .. } = callee
            && let Some(object_ty) = self
                .result
                .expression_types_by_id
                .get(&self.expression_ids.id(object))
                .cloned()
        {
            let prefix = format!("#recv_exp:{}:{}:", call_id.source.0, call_id.local);
            let mut holes: Vec<(String, Type)> = Vec::new();
            let receiver_template = map_type(&object_ty, &mut |ty| {
                if matches!(
                    ty,
                    Type::Unknown | Type::IntegerInference(_) | Type::FloatInference(_)
                ) {
                    let var = format!("{prefix}{}", holes.len());
                    holes.push((var.clone(), ty.clone()));
                    Some(Type::Variable(var))
                } else {
                    None
                }
            });
            if !holes.is_empty() {
                if let Type::Function {
                    parameters: Some(template_params),
                    return_type: template_return,
                } = self.field_type(&receiver_template, name)
                {
                    let mut recv_subs = HashMap::new();
                    infer_type_variables(&template_return, expected, &mut recv_subs);
                    for (parameter, argument) in template_params.iter().zip(arguments) {
                        let id = self.expression_ids.id(argument);
                        if let Some(actual) = self.result.expression_types_by_id.get(&id) {
                            let actual = Self::callback_argument_type(
                                &parameter.substitute(&recv_subs),
                                actual,
                            );
                            infer_type_variables(parameter, &actual, &mut recv_subs);
                        }
                    }
                    let resolved_receiver =
                        map_type(&receiver_template.substitute(&recv_subs), &mut |ty| {
                            let Type::Variable(var) = ty else {
                                return None;
                            };
                            holes
                                .iter()
                                .find(|(name, _)| *name == *var)
                                .map(|(_, original)| original.clone())
                        });
                    if resolved_receiver != object_ty {
                        self.apply_expected_type(object, &resolved_receiver);
                        let updated_fn = self.field_type(&resolved_receiver, name);
                        if matches!(updated_fn, Type::Function { .. }) {
                            self.result
                                .expression_types_by_id
                                .insert(callee_id, updated_fn);
                        }
                    }
                } else if let Some(resolved_receiver) =
                    self.infer_builtin_inherent_receiver_from_expected(&object_ty, name, expected)
                {
                    self.apply_expected_type(object, &resolved_receiver);
                    let updated_fn = self.field_type(&resolved_receiver, name);
                    if matches!(updated_fn, Type::Function { .. }) {
                        self.result
                            .expression_types_by_id
                            .insert(callee_id, updated_fn);
                        self.unresolved.remove(&callee_id);
                    }
                }
            }
        }
        let Some(Type::Function {
            parameters: Some(parameters),
            return_type,
        }) = self.result.expression_types_by_id.get(&callee_id).cloned()
        else {
            return;
        };
        let mut return_subs = HashMap::new();
        infer_type_variables(&return_type, expected, &mut return_subs);
        if let (Type::Result(ok_pat, err_pat), Type::Result(ok_exp, err_exp)) =
            (return_type.as_ref(), expected)
        {
            infer_type_variables(ok_pat, ok_exp, &mut return_subs);
            let resolved_err = self
                .declaration_types
                .resolve_canonical(&err_pat.substitute(&return_subs));
            infer_type_variables(&resolved_err, err_exp, &mut return_subs);
        }
        let mut substitutions = return_subs.clone();
        for (parameter, argument) in parameters.iter().zip(arguments) {
            let id = self.expression_ids.id(argument);
            if let Some(actual) = self.result.expression_types_by_id.get(&id) {
                let actual =
                    Self::callback_argument_type(&parameter.substitute(&substitutions), actual);
                infer_type_variables(parameter, &actual, &mut substitutions);
            }
        }
        for (parameter, argument) in parameters.iter().zip(arguments) {
            let allow_reborrow =
                matches!(parameter.substitute(&return_subs), Type::Reference { .. });
            self.apply_expected_type_mode(
                argument,
                &parameter.substitute(&substitutions),
                allow_reborrow,
            );
        }
        let resolved_return = self
            .declaration_types
            .resolve_canonical(&return_type.substitute(&substitutions));
        let member_return = if matches!(callee, Expr::Member { .. })
            && *return_type != Type::Unknown
            && !return_type.is_concrete_type()
        {
            if resolved_return.is_type_witness() {
                Some(resolved_return)
            } else if expected.is_type_witness() {
                Some(expected.clone())
            } else {
                None
            }
        } else {
            None
        };
        if let Some(final_return) = member_return {
            self.result.expression_types_by_id.insert(
                callee_id,
                Type::function(
                    parameters
                        .iter()
                        .map(|p| p.substitute(&substitutions))
                        .collect(),
                    final_return.clone(),
                ),
            );
            self.record_compatible_type(expression, &final_return);
        } else if *return_type != Type::Unknown {
            self.record_compatible_type(expression, expected);
        }
    }

    fn infer_builtin_inherent_receiver_from_expected(
        &self,
        object_ty: &Type,
        member: &str,
        expected: &Type,
    ) -> Option<Type> {
        let mut resolved = None;
        let canonical_obj = self.declaration_types.resolve_canonical(object_ty);
        for implementation in crate::builtin_impls() {
            if implementation.trait_type.is_some() {
                continue;
            }
            let Some(method) = implementation.methods.iter().find(|m| m.name == member) else {
                continue;
            };
            let impl_target = self
                .declaration_types
                .resolve(&implementation.target, &implementation.module);
            let impl_return = method
                .return_type
                .as_ref()
                .map(|ty| {
                    crate::semantic::resolve_impl_self(
                        &self.declaration_types.resolve(ty, &implementation.module),
                        &impl_target,
                    )
                })
                .unwrap_or(Type::Unit);
            let mut bindings = HashMap::new();
            if crate::types::infer_generic_arguments(&impl_return, expected, &mut bindings).is_err()
            {
                continue;
            }
            if crate::types::infer_generic_arguments(&impl_target, &canonical_obj, &mut bindings)
                .is_err()
            {
                continue;
            }
            let candidate = impl_target.substitute(&bindings);
            if candidate == canonical_obj
                || crate::types::merge_types(&canonical_obj, &candidate).is_none()
            {
                continue;
            }
            if resolved.is_some() {
                return None;
            }
            resolved = Some(candidate);
        }
        resolved
    }
}
