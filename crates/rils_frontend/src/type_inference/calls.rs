//! Infer unresolved receiver arguments from a method's declared signature.

use super::*;

impl Inferencer<'_> {
    pub(super) fn has_declared_trait(&self, target: &Type, trait_name: &str) -> bool {
        let Type::Named { name, .. } = target else {
            return false;
        };
        let source_impl = self
            .types
            .get(name)
            .is_some_and(|definition| definition.implemented_traits.contains(trait_name));
        if self.declaration_types.is_declared_type(name) {
            return source_impl || self.declaration_types.implements_trait(target, trait_name);
        }
        source_impl
            || crate::standard_library::builtin_owner_name(target)
                .and_then(rils_builtins::builtin)
                .is_some_and(|declaration| {
                    crate::standard_library::builtin_declares_trait(declaration, trait_name)
                })
    }

    pub(super) fn blanket_member_type(&self, target: &Type, name: &str) -> Option<Type> {
        self.builtin_impl_function_type(target, None, name, true)
    }

    pub(super) fn builtin_impl_function_type(
        &self,
        target: &Type,
        required: Option<&Type>,
        name: &str,
        bound: bool,
    ) -> Option<Type> {
        let (id, receiver) = self
            .declaration_types
            .builtin_impl_method(target, required, name)?;
        let method = crate::specialize_builtin_impl(id, target, required, name)?;
        let skip = usize::from(bound && receiver.is_some());
        let method_bounds = method
            .generic_parameters
            .iter()
            .filter(|parameter| !parameter.bounds.is_empty())
            .map(|parameter| {
                let bounds = parameter
                    .bounds
                    .iter()
                    .map(|bound| self.syntax_type(bound))
                    .collect();
                (
                    parameter.name.clone(),
                    Type::BoundVariable {
                        name: parameter.name.clone(),
                        bounds,
                    },
                )
            })
            .collect::<HashMap<_, _>>();
        let bind_parameter = |ty: &Type| {
            let ty = self.syntax_type(ty);
            if method_bounds.is_empty() {
                ty
            } else {
                ty.substitute(&method_bounds)
            }
        };
        Some(Type::function(
            method
                .parameters
                .iter()
                .skip(skip)
                .map(|parameter| {
                    bind_parameter(parameter.type_annotation.as_ref().unwrap_or(&Type::Unknown))
                })
                .collect(),
            bind_parameter(method.return_type.as_ref().unwrap_or(&Type::Unit)),
        ))
    }

    pub(super) fn call_result(&mut self, function: &Type, arguments: &[Type]) -> Type {
        let callable = match function {
            Type::Variable(name) => self.lookup(name).map(|binding| binding.ty.clone()),
            _ => None,
        };
        let function = callable.as_ref().unwrap_or(function);
        let signature = match function {
            Type::BoundVariable { bounds, .. } => bounds.iter().find_map(|bound| {
                crate::semantic::callable_contract_signature(&self.syntax_type(bound))
            }),
            _ => None,
        };
        let function = signature.as_ref().unwrap_or(function);
        // Substitute established numeric constraints before matching a callback
        // signature. Leave unconstrained literals available to later contexts.
        let mut fixed_numeric = |ty: &Type| match ty {
            Type::IntegerInference(variable) | Type::FloatInference(variable) => {
                let root = self.numeric_root(*variable);
                self.numeric_fixed.get(&root).cloned()
            }
            _ => None,
        };
        let function = map_type(function, &mut fixed_numeric);
        let mut arguments = arguments
            .iter()
            .map(|ty| map_type(ty, &mut fixed_numeric))
            .collect::<Vec<_>>();
        if let Type::Function {
            parameters: Some(parameters),
            ..
        } = &function
        {
            for (expected, actual) in parameters.iter().zip(&mut arguments) {
                *actual = Self::callback_argument_type(expected, actual);
            }
        }
        let result = function_call_result(&function, &arguments);
        self.declaration_types.resolve_canonical(&result)
    }

    /// Instantiate a callback's own generic parameters in a separate scope
    /// before inferring the containing call. Otherwise `fn<T>(T) -> T` passed
    /// to `fn(E) -> F` can incorrectly bind the caller's E and F to that T.
    pub(super) fn callback_argument_type(expected: &Type, actual: &Type) -> Type {
        let signature = match expected {
            Type::BoundVariable { bounds, .. } => bounds
                .iter()
                .find_map(crate::semantic::callable_contract_signature),
            _ => None,
        };
        let expected = signature.as_ref().unwrap_or(expected);
        let (
            Type::Function {
                parameters: Some(expected),
                ..
            },
            Type::Function {
                parameters: Some(actual_parameters),
                ..
            },
        ) = (expected, actual)
        else {
            return actual.clone();
        };
        let mut bindings = HashMap::new();
        for (parameter, input) in actual_parameters.iter().zip(expected) {
            infer_type_variables(parameter, input, &mut bindings);
        }
        actual.substitute(&bindings)
    }

    pub(super) fn trait_call_type(&self, callee: &Expr, arguments: &[Type]) -> Option<Type> {
        let (segments, owner_arguments) = match callee {
            Expr::Path { segments, .. } => (segments, &[][..]),
            Expr::GenericPath {
                segments,
                owner_arguments,
                ..
            } => (segments, owner_arguments.as_slice()),
            _ => return None,
        };
        let (method, owner) = segments.split_last()?;
        let owner = owner.join("::");
        let required = self.declaration_types.resolve(
            &Type::Named {
                name: owner.clone(),
                arguments: owner_arguments
                    .iter()
                    .map(|ty| self.syntax_type(ty))
                    .collect(),
            },
            &self.module_path,
        );
        let Type::Named { name, .. } = &required else {
            return None;
        };
        if self
            .declaration_types
            .trait_receiver_mode(&required, method)
            .is_none()
        {
            self.declaration_types.trait_parameters(name)?;
            let signature = self
                .declaration_types
                .trait_member_type(&required, &Type::Unknown, method)
                .or_else(|| {
                    crate::standard_library::builtin_trait_name(name).and_then(|trait_name| {
                        crate::standard_library::builtin_trait_member_type(
                            trait_name,
                            &Type::Unknown,
                            method,
                        )
                    })
                })?;
            let Type::Function {
                parameters: Some(parameters),
                return_type,
            } = signature
            else {
                return None;
            };
            if parameters.len() != arguments.len() {
                return None;
            }
            let mut subs = HashMap::new();
            for (expected, actual) in parameters.iter().zip(arguments) {
                infer_type_variables(expected, actual, &mut subs);
            }
            let params = parameters
                .into_iter()
                .map(|ty| {
                    map_type(&ty.substitute(&subs), &mut |ty| {
                        matches!(ty, Type::Variable(_) | Type::Associated { .. })
                            .then_some(Type::Unknown)
                    })
                })
                .collect();
            let ret = map_type(&return_type.substitute(&subs), &mut |ty| {
                matches!(ty, Type::Variable(_) | Type::Associated { .. }).then_some(Type::Unknown)
            });
            return Some(Type::function(params, ret));
        }
        let target =
            self.declaration_types
                .trait_call_self(&required, method, arguments.first()?)?;
        if let Some((_, kind)) = self
            .declaration_types
            .type_path_symbol(&owner, &self.module_path)
        {
            if kind != crate::analysis::SymbolKind::Trait {
                return None;
            }
            let required = self.declaration_types.trait_instance(target, &required)?;
            if self.declaration_types.trait_obligation(target, &required)
                != crate::semantic::TraitObligation::Satisfied
            {
                return None;
            }
            return self
                .declaration_types
                .trait_member_type(&required, target, method);
        }
        let declaration =
            rils_builtins::builtin(crate::standard_library::builtin_trait_name(name)?)?;
        let receiver_mode = declaration.member(method)?.receiver?;
        let mut member_signature =
            crate::standard_library::builtin_trait_member_type(declaration.path, target, method)?;
        if declaration.path == "Iterator"
            && let Some(inner) = crate::standard_library::iterator_copied_or_cloned_item(
                &self.declaration_types,
                target,
                method,
            )
        {
            member_signature = member_signature.substitute(&HashMap::from([("T".into(), inner)]));
        }
        let Type::Function {
            parameters: Some(mut parameters),
            return_type,
        } = member_signature
        else {
            return None;
        };
        parameters.insert(
            0,
            match receiver_mode {
                rils_builtins::ReceiverMode::Owned => target.clone(),
                rils_builtins::ReceiverMode::Shared | rils_builtins::ReceiverMode::Mutable => {
                    Type::Reference {
                        mutable: receiver_mode == rils_builtins::ReceiverMode::Mutable,
                        inner: Box::new(target.clone()),
                    }
                }
            },
        );
        let function = map_type(&Type::function(parameters, *return_type), &mut |ty| {
            // These types come from the selected standard declaration and an
            // already resolved receiver, not syntax in the caller's module.
            // Resolving them there again could rebind Iterator::Item to a local
            // same-name trait even for a fully qualified standard trait call.
            let resolved = self.declaration_types.resolve_canonical(ty);
            (resolved != *ty).then_some(resolved)
        });
        let Type::Named { name, arguments } = target else {
            return Some(function);
        };
        let Some(definition) = self.types.get(name) else {
            return Some(function);
        };
        let substitutions = definition
            .generic_parameters
            .iter()
            .cloned()
            .zip(arguments.iter().cloned())
            .collect::<HashMap<_, _>>();
        Some(map_type(&function, &mut |ty| {
            let Type::Associated {
                base,
                trait_name,
                name,
                arguments,
                ..
            } = ty
            else {
                return None;
            };
            if base.as_ref() != target || !arguments.is_empty() {
                return None;
            }
            let owner = trait_name.as_deref().unwrap_or(declaration.path);
            let owner = owner.rsplit("::").next()?;
            definition
                .associated_types
                .get(&(owner.to_owned(), name.clone()))
                .map(|ty| ty.substitute(&substitutions))
        }))
    }

    pub(super) fn associated_trait_call_type(
        &mut self,
        callee: &Expr,
        arguments: &[Type],
    ) -> Option<Type> {
        self.associated_trait_call_type_with_result(callee, arguments, None)
    }

    pub(super) fn associated_trait_call_type_with_result(
        &mut self,
        callee: &Expr,
        arguments: &[Type],
        expected: Option<&Type>,
    ) -> Option<Type> {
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
        let member = segments.last()?;
        let mut owner =
            self.with_parameter_bounds(&self.associated_owner(segments, owner_arguments)?);
        if let Type::Named { name, arguments } = &mut owner {
            if self.declaration_types.trait_parameters(name).is_some() {
                return None;
            }
            if arguments.is_empty() {
                if let Some(parameters) = self.declaration_types.type_parameter_names(name) {
                    arguments.extend(
                        parameters
                            .into_iter()
                            .map(|p| Type::Variable(format!("#owner:{name}:{p}"))),
                    );
                } else if let Some(definition) = self.types.get(name) {
                    arguments.extend(
                        definition
                            .generic_parameters
                            .iter()
                            .map(|p| Type::Variable(format!("#owner:{name}:{p}"))),
                    );
                } else if let Some(builtin) =
                    crate::standard_library::builtin_named_declaration(name)
                {
                    arguments.extend(
                        builtin
                            .type_parameters
                            .iter()
                            .map(|p| Type::Variable(format!("#owner:{name}:{p}"))),
                    );
                }
            }
        }
        let mut candidates = self
            .declaration_types
            .associated_trait_call_candidates(&owner, member, arguments, expected);
        if candidates.is_empty() || candidates.len() > 1 {
            let fixed_arguments = arguments
                .iter()
                .map(|ty| self.resolve_type(ty))
                .collect::<Vec<_>>();
            if fixed_arguments != arguments {
                candidates = self.declaration_types.associated_trait_call_candidates(
                    &owner,
                    member,
                    &fixed_arguments,
                    expected,
                );
            }
        }
        let [(_, required, signature)] = candidates.as_slice() else {
            return None;
        };
        let mut signature = signature.clone();
        if !method_arguments.is_empty()
            && let Some(params) = self
                .declaration_types
                .trait_method_parameters(required, member)
        {
            let subs = params
                .iter()
                .map(|p| p.name.clone())
                .zip(method_arguments.iter().map(|ty| self.syntax_type(ty)))
                .collect();
            signature = signature.substitute(&subs);
        }
        Some(signature)
    }

    pub(super) fn constrained_member_call_type(
        &mut self,
        callee: &Expr,
        arguments: &[Type],
    ) -> Option<Type> {
        let Expr::Member { object, name, .. } = callee else {
            return None;
        };
        let receiver = self
            .result
            .expression_types_by_id
            .get(&self.expression_ids.id(object))?
            .clone();
        let target = self
            .declaration_types
            .member_target(&receiver, name)
            .clone();
        let mut candidates = self
            .declaration_types
            .member_call_candidates(&target, name, arguments);
        if candidates.is_empty() || candidates.len() > 1 {
            let fixed_target = self.resolve_type(&target);
            let fixed_arguments = arguments
                .iter()
                .map(|ty| self.resolve_type(ty))
                .collect::<Vec<_>>();
            if fixed_target != target || fixed_arguments != arguments {
                candidates = self.declaration_types.member_call_candidates(
                    &fixed_target,
                    name,
                    &fixed_arguments,
                );
                if candidates.len() == 1 {
                    self.unify(&target, &fixed_target);
                }
            }
        }
        if let [
            (
                _,
                Type::Function {
                    parameters: Some(parameters),
                    return_type,
                },
            ),
        ] = candidates.as_slice()
        {
            return Some(Type::function(
                parameters.get(1..)?.to_vec(),
                (**return_type).clone(),
            ));
        }
        if arguments.is_empty()
            && matches!(name.as_str(), "into" | "try_into")
            && !self.declaration_types.has_field(&target, name)
            && !self.declaration_types.has_inherent_method(&target, name)
        {
            let has_other_satisfied = self
                .declaration_types
                .member_candidates(&target, name)
                .is_some_and(|list| {
                    list.iter()
                        .any(|(_, status)| *status == crate::semantic::TraitObligation::Satisfied)
                });
            if !has_other_satisfied {
                let ret = if name == "try_into" {
                    Type::Result(Box::new(Type::Unknown), Box::new(Type::Unknown))
                } else {
                    Type::Unknown
                };
                return Some(Type::function(Vec::new(), ret));
            }
        }
        None
    }

    pub(super) fn partial_member_call_type(
        &mut self,
        callee: &Expr,
        arguments: &[Type],
        id: ExprId,
    ) -> Option<Type> {
        let Expr::Member { object, name, .. } = callee else {
            return None;
        };
        let object_id = self.expression_ids.id(object);
        let ty = self.result.expression_types_by_id.get(&object_id)?;
        let prefix = format!("#receiver:{}:{}:", id.source.0, id.local);
        let mut serial = 0;
        let receiver = map_type(ty, &mut |ty| {
            if *ty != Type::Unknown {
                return None;
            }
            let name = format!("{prefix}{serial}");
            serial += 1;
            Some(Type::Variable(name))
        });
        if serial == 0 {
            return None;
        }
        let function = self.field_type(&receiver, name);
        let Type::Function {
            parameters: Some(parameters),
            ..
        } = &function
        else {
            return None;
        };
        let mut substitutions = HashMap::new();
        for (parameter, argument) in parameters.iter().zip(arguments) {
            infer_type_variables(parameter, argument, &mut substitutions);
        }
        let mut unresolved = false;
        let receiver = map_type(&receiver.substitute(&substitutions), &mut |ty| {
            if matches!(ty, Type::Variable(name) if name.starts_with(&prefix)) {
                unresolved = true;
                Some(Type::Unknown)
            } else {
                None
            }
        });
        if !unresolved {
            self.apply_expected_type(object, &receiver);
        }
        let function = map_type(&function.substitute(&substitutions), &mut |ty| {
            matches!(ty, Type::Variable(name) if name.starts_with(&prefix)).then_some(Type::Unknown)
        });
        let callee_id = self.expression_ids.id(callee);
        self.result
            .expression_types_by_id
            .insert(callee_id, function.clone());
        Some(function)
    }
}

pub(super) fn map_type(ty: &Type, replace: &mut impl FnMut(&Type) -> Option<Type>) -> Type {
    if let Some(ty) = replace(ty) {
        return ty;
    }
    match ty {
        Type::BoundVariable { name, bounds } => Type::BoundVariable {
            name: name.clone(),
            bounds: bounds
                .iter()
                .map(|bound| map_type(bound, replace))
                .collect(),
        },
        Type::Named { name, arguments } => Type::Named {
            name: name.clone(),
            arguments: arguments.iter().map(|ty| map_type(ty, replace)).collect(),
        },
        Type::ConstrainedTrait {
            name,
            arguments,
            bindings,
        } => Type::ConstrainedTrait {
            name: name.clone(),
            arguments: arguments.iter().map(|ty| map_type(ty, replace)).collect(),
            bindings: bindings
                .iter()
                .map(|(item, ty)| (item.clone(), map_type(ty, replace)))
                .collect(),
        },
        Type::Associated {
            base,
            trait_name,
            trait_arguments,
            name,
            arguments,
        } => Type::Associated {
            base: Box::new(map_type(base, replace)),
            trait_name: trait_name.clone(),
            trait_arguments: trait_arguments
                .iter()
                .map(|ty| map_type(ty, replace))
                .collect(),
            name: name.clone(),
            arguments: arguments.iter().map(|ty| map_type(ty, replace)).collect(),
        },
        Type::Option(item) => Type::Option(Box::new(map_type(item, replace))),
        Type::Result(ok, error) => Type::Result(
            Box::new(map_type(ok, replace)),
            Box::new(map_type(error, replace)),
        ),
        Type::Reference { mutable, inner } => Type::Reference {
            mutable: *mutable,
            inner: Box::new(map_type(inner, replace)),
        },
        Type::Tuple(items) => Type::Tuple(items.iter().map(|ty| map_type(ty, replace)).collect()),
        Type::Array { element, length } => Type::Array {
            element: Box::new(map_type(element, replace)),
            length: *length,
        },
        Type::Slice(element) => Type::Slice(Box::new(map_type(element, replace))),
        Type::ArrayParameter { element, length } => Type::ArrayParameter {
            element: Box::new(map_type(element, replace)),
            length: length.clone(),
        },
        Type::Function {
            parameters,
            return_type,
        } => Type::Function {
            parameters: parameters
                .as_ref()
                .map(|items| items.iter().map(|ty| map_type(ty, replace)).collect()),
            return_type: Box::new(map_type(return_type, replace)),
        },
        _ => ty.clone(),
    }
}
