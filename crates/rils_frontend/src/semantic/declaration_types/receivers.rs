//! Receiver ownership follows the selected declaration, including trait identity.
use super::*;
use rils_builtins::ReceiverMode;

pub(crate) struct SourceMethodInstance {
    pub definition: crate::Span,
    pub source_method: SourceMethodId,
    pub bindings: HashMap<String, Type>,
    pub method_parameters: Vec<crate::ast::GenericParameter>,
    pub method_module: Vec<String>,
    pub missing_bounds: Vec<(Type, Type)>,
    pub signature: Option<Type>,
    pub receiver: Option<Type>,
}

#[derive(Clone, Debug)]
pub(super) struct InherentImplementation {
    pub span: crate::Span,
    pub parameters: Vec<crate::ast::GenericParameter>,
    pub target: Type,
    pub methods: HashMap<String, super::method_signature::InherentMethod>,
    pub module: Vec<String>,
}

impl InherentImplementation {
    pub(super) fn target_bindings_with_resolved(
        &self,
        declarations: &DeclarationTypeResolver,
        resolved_target: &Type,
        target: &Type,
    ) -> Option<HashMap<String, Type>> {
        // An inference hole can unify with any type. It does not identify an impl owner.
        if matches!(
            target,
            Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
        ) {
            return None;
        }
        let mut matcher = super::impl_matching::ImplMatcher::new(&self.parameters);
        if !matcher.matches(resolved_target, target) {
            return None;
        }
        let _ = crate::semantic::infer_callable_generics(
            &self.parameters,
            &mut matcher.bindings,
            |bound, known| declarations.resolve(&bound.substitute(known), &self.module),
        );
        if self
            .parameters
            .iter()
            .any(|p| !p.bounds.is_empty() && !matcher.bindings.contains_key(&p.name))
        {
            return None;
        }
        Some(matcher.bindings)
    }

    pub(super) fn matches_target_with_resolved(
        &self,
        declarations: &DeclarationTypeResolver,
        resolved_target: &Type,
        target: &Type,
    ) -> bool {
        let Some(bindings) =
            self.target_bindings_with_resolved(declarations, resolved_target, target)
        else {
            return false;
        };
        self.requirements(declarations, &bindings)
            .all(|(actual, bound)| {
                declarations.trait_obligation(actual, &bound) == TraitObligation::Satisfied
            })
    }

    fn method_bindings_with_resolved(
        &self,
        declarations: &DeclarationTypeResolver,
        resolved_target: &Type,
        target: &Type,
        member: &str,
    ) -> Option<(
        &super::method_signature::InherentMethod,
        HashMap<String, Type>,
    )> {
        let method = self.methods.get(member)?;
        let bindings = self.target_bindings_with_resolved(declarations, resolved_target, target)?;
        Some((method, bindings))
    }

    fn method_bindings(
        &self,
        declarations: &DeclarationTypeResolver,
        target: &Type,
        member: &str,
    ) -> Option<(
        &super::method_signature::InherentMethod,
        HashMap<String, Type>,
    )> {
        if matches!(
            target,
            Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
        ) {
            return None;
        }
        let method = self.methods.get(member)?;
        let resolved_target = declarations.resolve(&self.target, &self.module);
        let bindings =
            self.target_bindings_with_resolved(declarations, &resolved_target, target)?;
        Some((method, bindings))
    }

    fn requirements<'a>(
        &'a self,
        declarations: &'a DeclarationTypeResolver,
        bindings: &'a HashMap<String, Type>,
    ) -> impl Iterator<Item = (&'a Type, Type)> {
        self.parameters.iter().flat_map(move |parameter| {
            parameter.bounds.iter().map(move |bound| {
                (
                    &bindings[&parameter.name],
                    declarations
                        .resolve(bound, &self.module)
                        .substitute(bindings),
                )
            })
        })
    }

    pub(super) fn matching_method_with_resolved(
        &self,
        declarations: &DeclarationTypeResolver,
        resolved_target: &Type,
        target: &Type,
        member: &str,
    ) -> Option<(
        &super::method_signature::InherentMethod,
        HashMap<String, Type>,
    )> {
        let (method, bindings) =
            self.method_bindings_with_resolved(declarations, resolved_target, target, member)?;
        let eligible = self
            .requirements(declarations, &bindings)
            .all(|(actual, bound)| {
                declarations.trait_obligation(actual, &bound) == TraitObligation::Satisfied
            });
        eligible.then_some((method, bindings))
    }

    pub(super) fn matching_method(
        &self,
        declarations: &DeclarationTypeResolver,
        target: &Type,
        member: &str,
    ) -> Option<(
        &super::method_signature::InherentMethod,
        HashMap<String, Type>,
    )> {
        let (method, bindings) = self.method_bindings(declarations, target, member)?;
        let eligible = self
            .requirements(declarations, &bindings)
            .all(|(actual, bound)| {
                declarations.trait_obligation(actual, &bound) == TraitObligation::Satisfied
            });
        eligible.then_some((method, bindings))
    }

    pub(super) fn resolved_method_types(
        &self,
        declarations: &DeclarationTypeResolver,
        method: &super::method_signature::InherentMethod,
    ) -> (Type, Option<Type>) {
        let target = declarations.resolve(&self.target, &self.module);
        let bounds = self
            .parameters
            .iter()
            .chain(&method.generic_parameters)
            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
            .collect::<HashMap<_, _>>();
        let bound_types = bounds
            .iter()
            .filter(|(_, bounds)| !bounds.is_empty())
            .map(|(name, bounds)| {
                (
                    name.clone(),
                    Type::BoundVariable {
                        name: name.clone(),
                        bounds: bounds.clone(),
                    },
                )
            })
            .collect();
        let signature_type = |ty: &Type| {
            let ty = declarations.qualify_projections(
                &ty.substitute(&bound_types),
                &bounds,
                &self.module,
            );
            let ty = declarations.resolve(&ty, &self.module);
            resolve_impl_self(&ty, &target)
        };
        let receiver = method.receiver.map(|_| {
            method
                .receiver_type
                .as_ref()
                .map_or_else(|| target.clone(), signature_type)
        });
        let signature = match &method.signature {
            Type::Function {
                parameters: Some(parameters),
                return_type,
            } => Type::function(
                parameters
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| {
                        if *ty == Type::Unknown {
                            method
                                .inferred_parameters
                                .get(index)
                                .and_then(|inferred| inferred.as_ref())
                                .map(|inferred| {
                                    resolve_impl_self(
                                        &declarations.resolve_canonical(inferred),
                                        &target,
                                    )
                                })
                                .unwrap_or(Type::Unknown)
                        } else {
                            signature_type(ty)
                        }
                    })
                    .collect(),
                if **return_type == Type::Unknown {
                    method
                        .inferred_return
                        .as_ref()
                        .map(|inferred| {
                            resolve_impl_self(&declarations.resolve_canonical(inferred), &target)
                        })
                        .unwrap_or(Type::Unknown)
                } else {
                    signature_type(return_type)
                },
            ),
            other => signature_type(other),
        };
        (signature, receiver)
    }
}

pub(crate) fn resolve_impl_self(ty: &Type, target: &Type) -> Type {
    match ty {
        Type::Named { name, arguments } if name == "Self" && arguments.is_empty() => target.clone(),
        Type::Option(inner) => Type::Option(Box::new(resolve_impl_self(inner, target))),
        Type::Result(ok, error) => Type::Result(
            Box::new(resolve_impl_self(ok, target)),
            Box::new(resolve_impl_self(error, target)),
        ),
        Type::Tuple(elements) => Type::Tuple(
            elements
                .iter()
                .map(|element| resolve_impl_self(element, target))
                .collect(),
        ),
        Type::Array { element, length } => Type::Array {
            element: Box::new(resolve_impl_self(element, target)),
            length: *length,
        },
        Type::ArrayParameter { element, length } => Type::ArrayParameter {
            element: Box::new(resolve_impl_self(element, target)),
            length: length.clone(),
        },
        Type::Slice(element) => Type::Slice(Box::new(resolve_impl_self(element, target))),
        Type::Reference { mutable, inner } => Type::Reference {
            mutable: *mutable,
            inner: Box::new(resolve_impl_self(inner, target)),
        },
        Type::Function {
            parameters,
            return_type,
        } => Type::Function {
            parameters: parameters.as_ref().map(|parameters| {
                parameters
                    .iter()
                    .map(|parameter| resolve_impl_self(parameter, target))
                    .collect()
            }),
            return_type: Box::new(resolve_impl_self(return_type, target)),
        },
        Type::Named { name, arguments } => Type::Named {
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| resolve_impl_self(argument, target))
                .collect(),
        },
        Type::ConstrainedTrait {
            name,
            arguments,
            bindings,
        } => Type::ConstrainedTrait {
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| resolve_impl_self(argument, target))
                .collect(),
            bindings: bindings
                .iter()
                .map(|(item, ty)| (item.clone(), resolve_impl_self(ty, target)))
                .collect(),
        },
        Type::Associated {
            base,
            trait_name,
            trait_arguments,
            name,
            arguments,
        } => Type::Associated {
            base: Box::new(resolve_impl_self(base, target)),
            trait_name: trait_name.clone(),
            trait_arguments: trait_arguments
                .iter()
                .map(|argument| resolve_impl_self(argument, target))
                .collect(),
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| resolve_impl_self(argument, target))
                .collect(),
        },
        other => other.clone(),
    }
}

impl DeclarationTypeResolver {
    /// A unique declaration can provide a signature before an omitted owner
    /// argument is known. Its obligations must be checked after inference.
    pub(crate) fn inherent_method_template(
        &self,
        target: &Type,
        member: &str,
    ) -> Option<SourceMethodInstance> {
        let index = self.impl_index();
        let mut selected: Option<(usize, HashMap<String, Type>)> = None;
        let try_match = |decl: &InherentImplementation, resolved_target: Option<&Type>| {
            if !decl.methods.contains_key(member) {
                return None;
            }
            let pattern_buf;
            let pattern = match resolved_target {
                Some(ty) => ty,
                None => {
                    pattern_buf = self.resolve(&decl.target, &decl.module);
                    &pattern_buf
                }
            };
            decl.method_bindings_with_resolved(self, pattern, target, member)
                .or_else(|| {
                    // A bare owner can name a concrete specialization such as Wrap<i32>.
                    // Only the omitted arguments may be inferred in this direction.
                    let mut inferred = HashMap::new();
                    crate::types::infer_generic_arguments(target, pattern, &mut inferred).ok()?;
                    inferred.retain(|name, ty| name.starts_with('#') && ty.is_concrete_type());
                    if inferred.is_empty() {
                        return None;
                    }
                    decl.method_bindings_with_resolved(
                        self,
                        pattern,
                        &target.substitute(&inferred),
                        member,
                    )
                })
                .map(|(_, bindings)| bindings)
        };
        if let Some(index) = &index {
            if let Some(indices) = index.inherent_by_method.get(member) {
                for &idx in indices {
                    if let Some(bindings) = try_match(
                        &self.inherent_methods[idx],
                        Some(&index.inherent_targets[idx]),
                    ) {
                        if selected.is_some() {
                            return None;
                        }
                        selected = Some((idx, bindings));
                    }
                }
            }
        } else {
            for (idx, decl) in self.inherent_methods.iter().enumerate() {
                if let Some(bindings) = try_match(decl, None) {
                    if selected.is_some() {
                        return None;
                    }
                    selected = Some((idx, bindings));
                }
            }
        }
        let (idx, bindings) = selected?;
        let decl = &self.inherent_methods[idx];
        let method = decl.methods.get(member)?;
        let missing = decl
            .requirements(self, &bindings)
            .filter(|(actual, required)| {
                self.trait_obligation(actual, required) != TraitObligation::Satisfied
            })
            .map(|(actual, bound)| (actual.clone(), bound))
            .collect();
        let (signature, receiver) = decl.resolved_method_types(self, method);
        Some(SourceMethodInstance {
            definition: method.definition,
            source_method: SourceMethodId::new(decl.span, "", member),
            bindings,
            method_parameters: method.generic_parameters.clone(),
            method_module: decl.module.clone(),
            missing_bounds: missing,
            signature: Some(signature),
            receiver,
        })
    }
}

pub(super) fn source_receiver(parameters: &[crate::ast::Parameter]) -> Option<ReceiverMode> {
    let receiver = parameters
        .first()
        .filter(|parameter| parameter.name == "self")?;
    Some(match receiver.type_annotation {
        Some(Type::Reference { mutable: true, .. }) => ReceiverMode::Mutable,
        Some(Type::Reference { mutable: false, .. }) => ReceiverMode::Shared,
        _ => ReceiverMode::Owned,
    })
}

impl DeclarationTypeResolver {
    /// Recover Self from the first argument of a trait-qualified call. An
    /// owned receiver can itself be a reference and keeps that reference.
    pub(crate) fn trait_call_self<'a>(
        &self,
        required: &Type,
        member: &str,
        argument: &'a Type,
    ) -> Option<&'a Type> {
        Some(
            match (self.trait_receiver_mode(required, member)?, argument) {
                (ReceiverMode::Shared | ReceiverMode::Mutable, Type::Reference { inner, .. }) => {
                    inner
                }
                _ => argument,
            },
        )
    }

    pub fn trait_receiver_mode(&self, required: &Type, member: &str) -> Option<ReceiverMode> {
        let Type::Named { name, .. } = required else {
            return None;
        };
        if let Some(declaration) = self.traits.get(name) {
            let method = declaration
                .methods
                .iter()
                .find(|method| method.name == member)?;
            return source_receiver(&method.parameters);
        }
        crate::standard_library::builtin_trait_name(name)
            .and_then(|owner| rils_builtins::builtin_member(owner, member))
            .and_then(|method| method.receiver)
    }

    /// Select by the concrete receiver and full trait instance. A missing or
    /// ambiguous method has no ownership effect inferred from its spelling.
    pub fn member_receiver_mode(
        &self,
        receiver: &Type,
        member: &str,
        arguments: Option<&[Type]>,
    ) -> Option<ReceiverMode> {
        let (target, crossed_deref) = self.resolve_member_target(receiver, member);
        if self.has_field(&target, member) {
            return None;
        }
        let mut inherent_match: Option<Option<ReceiverMode>> = None;
        let mut ambiguous_inherent = false;
        if let Some(index) = self.impl_index() {
            if let Some(indices) = index.inherent_by_method.get(member) {
                for &idx in indices {
                    if let Some((method, _)) = self.inherent_methods[idx]
                        .matching_method_with_resolved(
                            self,
                            &index.inherent_targets[idx],
                            &target,
                            member,
                        )
                    {
                        if inherent_match.is_some() {
                            ambiguous_inherent = true;
                            break;
                        }
                        inherent_match = Some(method.receiver);
                    }
                }
            }
        } else {
            for implementation in &self.inherent_methods {
                if let Some((method, _)) = implementation.matching_method(self, &target, member) {
                    if inherent_match.is_some() {
                        ambiguous_inherent = true;
                        break;
                    }
                    inherent_match = Some(method.receiver);
                }
            }
        }
        if let Some(mode) = inherent_match {
            return (!ambiguous_inherent).then_some(mode).flatten();
        }
        let impl_receiver = if crossed_deref { &target } else { receiver };
        if let Some((_, Some(mode))) = self
            .builtin_impl_method(impl_receiver, None, member)
            .or_else(|| self.builtin_impl_method(&target, None, member))
        {
            return Some(mode);
        }
        if let Type::BoundVariable { bounds, .. } = &target {
            let candidates = self.bound_member_candidates(bounds, &target, member);
            let [(required, _)] = candidates.as_slice() else {
                return None;
            };
            return self.trait_receiver_mode(required, member);
        }
        if let Some(candidates) = self.member_candidates(&target, member) {
            let eligible = candidates
                .iter()
                .filter(|(_, result)| *result == TraitObligation::Satisfied)
                .collect::<Vec<_>>();
            if let [(required, _)] = eligible.as_slice() {
                return self.trait_receiver_mode(required, member);
            }
            if let Some(arguments) = arguments {
                let inferred = self.member_call_candidates(&target, member, arguments);
                if let [(required, _)] = inferred.as_slice() {
                    return self.trait_receiver_mode(required, member);
                }
            }
            // When multiple impls of the exact same trait exist (e.g. `Extend<char>` /
            // `Extend<&str>` on `string`) or a return-inferred blanket trait (`Into<U>` /
            // `TryInto<U>`) is the sole candidate, all candidates share the same receiver mode.
            let pool = if !eligible.is_empty() {
                eligible
            } else {
                candidates.iter().collect()
            };
            let first_trait = match pool.first() {
                Some((Type::Named { name, .. }, _)) => Some(name.as_str()),
                _ => None,
            };
            if let Some(first_name) = first_trait
                && pool.iter().all(|(required, _)| {
                    matches!(required, Type::Named { name, .. } if name == first_name)
                })
            {
                return self.trait_receiver_mode(&pool[0].0, member);
            }
            return None;
        }
        if !matches!(&target, Type::Named { name, .. } if self.is_declared_type(name)) {
            return crate::standard_library::builtin_receiver_mode(impl_receiver, member);
        }
        None
    }
}
