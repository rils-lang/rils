//! Associated projections use the same declarations in analysis and lowering.
use super::*;

impl DeclarationTypeResolver {
    fn associated_definitions(
        &self,
        declaration: &obligations::ImplementationDeclaration,
    ) -> Vec<crate::ast::AssociatedType> {
        let mut items = declaration.associated_types.clone();
        if let Type::Named { name, arguments } =
            self.resolve(&declaration.trait_type, &declaration.module)
            && let Some(required) = self.traits.get(&name)
        {
            let module = name.split("::").map(str::to_owned).collect::<Vec<_>>();
            let module = &module[..module.len() - 1];
            let bindings = required
                .parameters
                .iter()
                .map(|parameter| parameter.name.clone())
                .zip(arguments)
                .collect();
            for item in &required.associated_types {
                if items.iter().any(|existing| existing.name == item.name) {
                    continue;
                }
                let mut item = item.clone();
                item.value = item
                    .value
                    .map(|ty| self.resolve(&ty, module).substitute(&bindings));
                items.push(item);
            }
        }
        items
    }

    /// Explain a projection left unresolved after declaration normalization.
    pub fn projection_error(&self, ty: &Type) -> Option<String> {
        match ty {
            Type::Associated {
                base,
                trait_name,
                trait_arguments,
                name,
                ..
            } if matches!(base.as_ref(), Type::BoundVariable { .. }) => {
                let Type::BoundVariable { bounds, .. } = base.as_ref() else {
                    unreachable!()
                };
                let owner = trait_name.as_ref().map(|name| {
                    let required = Type::Named {
                        name: name.clone(),
                        arguments: trait_arguments.clone(),
                    };
                    self.trait_instance(base, &required).unwrap_or(required)
                });
                let candidates = self.bound_projection_owners(base, bounds, owner.as_ref(), name);
                match candidates.len() {
                    1 => None,
                    0 => Some(format!(
                        "associated type `{ty}` is not provided by its declared trait bounds"
                    )),
                    _ => Some(format!(
                        "associated type `{ty}` is ambiguous between {}; use a qualified trait path",
                        candidates
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                }
            }
            Type::Associated {
                base,
                trait_name,
                trait_arguments,
                name,
                ..
            } if base.is_concrete_type()
                && matches!(base.as_ref(), Type::Named { name, .. } if self.is_declared_type(name)) =>
            {
                let owner = trait_name.as_ref().map(|name| {
                    let required = Type::Named {
                        name: name.clone(),
                        arguments: trait_arguments.clone(),
                    };
                    self.trait_instance(base, &required).unwrap_or(required)
                });
                let candidates = self.associated_candidates(base, owner.as_ref(), name);
                let reason = if candidates.len() > 1 {
                    "is ambiguous"
                } else {
                    "has no applicable definition"
                };
                Some(format!(
                    "associated type `{ty}` {reason}; use a qualified trait path with satisfied bounds"
                ))
            }
            Type::Named { arguments, .. } | Type::Tuple(arguments) => {
                arguments.iter().find_map(|ty| self.projection_error(ty))
            }
            Type::ConstrainedTrait {
                arguments,
                bindings,
                ..
            } => arguments
                .iter()
                .chain(bindings.iter().map(|(_, ty)| ty))
                .find_map(|ty| self.projection_error(ty)),
            Type::Associated {
                base,
                trait_arguments,
                arguments,
                ..
            } => self
                .projection_error(base)
                .or_else(|| {
                    trait_arguments
                        .iter()
                        .find_map(|ty| self.projection_error(ty))
                })
                .or_else(|| arguments.iter().find_map(|ty| self.projection_error(ty))),
            Type::Option(inner)
            | Type::Slice(inner)
            | Type::Reference { inner, .. }
            | Type::Array { element: inner, .. }
            | Type::ArrayParameter { element: inner, .. } => self.projection_error(inner),
            Type::Result(ok, error) => self
                .projection_error(ok)
                .or_else(|| self.projection_error(error)),
            Type::Function {
                parameters,
                return_type,
            } => parameters
                .iter()
                .flatten()
                .find_map(|ty| self.projection_error(ty))
                .or_else(|| self.projection_error(return_type)),
            _ => None,
        }
    }

    /// Source candidates retain their trait identity even when their values agree.
    fn associated_candidates(&self, target: &Type, owner: Option<&Type>, name: &str) -> Vec<Type> {
        self.implementations
            .iter()
            .filter_map(|declaration| {
                if !self
                    .associated_definitions(declaration)
                    .iter()
                    .any(|item| item.name == name)
                {
                    return None;
                }
                let bindings = self.implementation_bindings(declaration, target, owner)?;
                let required = self
                    .resolve(&declaration.trait_type, &declaration.module)
                    .substitute(&bindings);
                owner
                    .is_none_or(|owner| owner == &required)
                    .then_some(required)
            })
            .collect()
    }

    pub(super) fn projection(
        &self,
        target: &Type,
        owner: Option<&Type>,
        name: &str,
        arguments: &[Type],
        visiting: &mut HashSet<String>,
    ) -> Option<Type> {
        if !has_projectable_head(target) {
            let Type::BoundVariable { bounds, .. } = target else {
                return None;
            };
            // Invalid bounds may be recursive aliases. Do not expand those again
            // through a fresh obligation query while normalizing a projection.
            if bounds.iter().any(|bound| {
                let (Type::Named { name, .. } | Type::ConstrainedTrait { name, .. }) = bound else {
                    return true;
                };
                let canonical = self
                    .path(name, &[], &mut HashSet::new())
                    .unwrap_or_else(|| name.clone());
                !self.traits.contains_key(&canonical)
                    && super::traits::builtin_trait_contract(&canonical).is_none()
            }) {
                return None;
            }
            if arguments.is_empty() {
                let mut bound_matches = Vec::new();
                for bound in bounds {
                    let Type::ConstrainedTrait {
                        name: bound_trait,
                        arguments: bound_args,
                        bindings,
                    } = bound
                    else {
                        continue;
                    };
                    let base = Type::Named {
                        name: bound_trait.clone(),
                        arguments: bound_args.clone(),
                    };
                    let resolved_base = self
                        .trait_instance(target, &base)
                        .unwrap_or_else(|| self.resolve_canonical(&base));
                    let owner_matches = owner.is_none_or(|owner| {
                        let resolved_owner = self
                            .trait_instance(target, owner)
                            .unwrap_or_else(|| self.resolve_canonical(owner));
                        super::bound_identity::same(&resolved_base, &resolved_owner)
                            || match (&resolved_base, &resolved_owner) {
                                (
                                    Type::Named {
                                        name: left,
                                        arguments: la,
                                    },
                                    Type::Named {
                                        name: right,
                                        arguments: ra,
                                    },
                                ) => {
                                    crate::standard_library::builtin_trait_name(left).is_some_and(
                                        |l| {
                                            crate::standard_library::builtin_trait_name(right)
                                                == Some(l)
                                        },
                                    ) && la.len() == ra.len()
                                        && la
                                            .iter()
                                            .zip(ra)
                                            .all(|(a, b)| super::bound_identity::same(a, b))
                                }
                                _ => false,
                            }
                    });
                    if !owner_matches {
                        continue;
                    }
                    for (item, ty) in bindings {
                        if item == name {
                            bound_matches.push(self.expand_canonical(ty, visiting));
                        }
                    }
                }
                bound_matches.dedup();
                if bound_matches.len() == 1 {
                    return bound_matches.pop();
                }
                if !bound_matches.is_empty() {
                    return None;
                }
            }
        }
        let mut candidates = Vec::new();
        let mut inspect_impl =
            |declaration: &obligations::ImplementationDeclaration,
             header: Option<&cache::ResolvedImplHeader>| {
                let Some(mut bindings) = (match header {
                    Some(h) => {
                        self.implementation_bindings_with_header(declaration, h, target, owner)
                    }
                    None => self.implementation_bindings(declaration, target, owner),
                }) else {
                    return;
                };
                let declared_trait = header
                    .map(|h| h.trait_type.clone())
                    .unwrap_or_else(|| self.resolve(&declaration.trait_type, &declaration.module));
                for associated in &self.associated_definitions(declaration) {
                    if associated.name != name
                        || associated.generic_parameters.len() != arguments.len()
                    {
                        continue;
                    }
                    bindings.insert("Self".into(), target.clone());
                    bindings.extend(
                        associated
                            .generic_parameters
                            .iter()
                            .map(|p| p.name.clone())
                            .zip(arguments.iter().cloned()),
                    );
                    let bounds = declaration
                        .parameters
                        .iter()
                        .chain(&associated.generic_parameters)
                        .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
                        .collect();
                    let Some(value) = associated.value.as_ref() else {
                        continue;
                    };
                    let value = self.qualify_projections_inner(
                        value,
                        &bounds,
                        &declaration.module,
                        visiting,
                    );
                    let value = crate::trait_defaults::resolve_associated_type(
                        value,
                        target,
                        &declared_trait.to_string(),
                        &[],
                    )
                    .substitute(&bindings);
                    candidates.push(self.expand(&value, &declaration.module, visiting));
                }
            };
        if let Some(index) = self.impl_index() {
            if let Some(indices) = index.by_assoc_type.get(name) {
                let owner_key = owner.and_then(|o| self.trait_head_key(o));
                for &idx in indices {
                    let header = &index.headers[idx];
                    if let Some(ref ok) = owner_key
                        && let Some(dk) = self.trait_head_key(&header.trait_type)
                        && dk != *ok
                    {
                        continue;
                    }
                    inspect_impl(&self.implementations[idx], Some(header));
                }
            }
        } else {
            for declaration in &self.implementations {
                inspect_impl(declaration, None);
            }
        }
        if candidates.len() == 1 {
            return candidates.pop();
        }
        if !candidates.is_empty() || !arguments.is_empty() {
            return None;
        }
        if !has_projectable_head(target) {
            return None;
        }
        if matches!(target, Type::Named { name, .. } if self.is_declared_type(name)) {
            return None;
        }
        if let Some(Type::Named {
            name: trait_name,
            arguments: trait_args,
        }) = owner
            && crate::standard_library::builtin_trait_name(trait_name) == Some("TryFrom")
            && trait_args.len() == 1
            && name == "Error"
            && let Some(error_name) = rils_builtins::numeric_try_from_error(target, &trait_args[0])
        {
            return Some(Type::named(error_name));
        }
        if let Some(owner) = owner
            && let Some((implementation, bindings)) =
                self.builtin_trait_implementation(target, owner)
            && let Some((_, result)) = implementation
                .associated_types
                .iter()
                .find(|(associated, _)| *associated == name)
        {
            return Some(crate::standard_library::resolve_member_pattern(
                *result, target, &bindings,
            ));
        }
        let (builtin, actual) = crate::standard_library::builtin_type_arguments(target)?;
        let bindings = builtin
            .type_parameters
            .iter()
            .map(|p| (*p).to_owned())
            .zip(actual.into_iter().cloned())
            .collect();
        let associated = crate::standard_library::builtin_associated_types(builtin);
        let mut candidates = associated.iter().filter(|((trait_name, member), _)| {
            member == name
                && owner.is_none_or(|owner| {
                    matches!(
                        owner,
                        Type::Named { name, arguments }
                            if arguments.is_empty()
                                && (name == trait_name
                                    || crate::standard_library::builtin_trait_name(name)
                                        .is_some_and(|l| {
                                            crate::standard_library::builtin_trait_name(trait_name)
                                                == Some(l)
                                        }))
                    )
                })
        });
        let (_, value) = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        Some(value.substitute(&bindings))
    }
}

fn has_projectable_head(target: &Type) -> bool {
    target.is_concrete_type()
        || matches!(
            target,
            Type::Named { .. }
                | Type::Reference { .. }
                | Type::Array { .. }
                | Type::ArrayParameter { .. }
                | Type::Slice(_)
                | Type::Option(_)
                | Type::Result(_, _)
                | Type::Tuple(_)
        )
}
