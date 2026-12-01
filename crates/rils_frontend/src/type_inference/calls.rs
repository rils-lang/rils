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
        let (id, _) = self
            .declaration_types
            .builtin_impl_method(target, required, name)?;
        let method = crate::specialize_builtin_impl(id, target, name)?;
        Some(Type::function(
            method
                .parameters
                .iter()
                .skip(usize::from(bound))
                .map(|parameter| {
                    self.syntax_type(parameter.type_annotation.as_ref().unwrap_or(&Type::Unknown))
                })
                .collect(),
            self.syntax_type(method.return_type.as_ref().unwrap_or(&Type::Unit)),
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
        function_call_result(&function, &arguments)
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
        let Expr::Path { segments, .. } = callee else {
            return None;
        };
        let (method, owner) = segments.split_last()?;
        let owner = owner.join("::");
        let required = self
            .declaration_types
            .resolve(&Type::named(&owner), &self.module_path);
        let Type::Named { name, .. } = &required else {
            return None;
        };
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
        let Type::Function {
            parameters: Some(mut parameters),
            return_type,
        } = crate::standard_library::builtin_trait_member_type(declaration.path, target, method)?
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
        if candidates.is_empty() {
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
        let [
            (
                _,
                Type::Function {
                    parameters: Some(parameters),
                    return_type,
                },
            ),
        ] = candidates.as_slice()
        else {
            return None;
        };
        Some(Type::function(
            parameters.get(1..)?.to_vec(),
            (**return_type).clone(),
        ))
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
