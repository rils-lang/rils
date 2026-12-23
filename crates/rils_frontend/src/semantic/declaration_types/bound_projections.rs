//! Bind an associated name to its declared trait before substituting its receiver.
use super::*;

impl DeclarationTypeResolver {
    pub fn qualify_projections(
        &self,
        ty: &Type,
        bounds: &HashMap<String, Vec<Type>>,
        module: &[String],
    ) -> Type {
        self.qualify_projections_inner(ty, bounds, module, &mut HashSet::new())
    }

    pub(super) fn qualify_projections_inner(
        &self,
        ty: &Type,
        bounds: &HashMap<String, Vec<Type>>,
        module: &[String],
        visiting: &mut HashSet<String>,
    ) -> Type {
        let child = |ty: &Type, visiting: &mut HashSet<String>| {
            Box::new(self.qualify_projections_inner(ty, bounds, module, visiting))
        };
        let children = |types: &[Type], visiting: &mut HashSet<String>| {
            types
                .iter()
                .map(|ty| self.qualify_projections_inner(ty, bounds, module, visiting))
                .collect()
        };
        match ty {
            Type::Associated {
                base,
                trait_name,
                trait_arguments,
                name,
                arguments,
            } => {
                let parameter = match base.as_ref() {
                    Type::Variable(name) | Type::BoundVariable { name, .. } => Some(name),
                    Type::Named { name, arguments }
                        if arguments.is_empty() && bounds.contains_key(name) =>
                    {
                        Some(name)
                    }
                    _ => None,
                };
                let assumptions = if let Type::BoundVariable { bounds, .. } = base.as_ref() {
                    Some(bounds.clone())
                } else {
                    parameter
                        .and_then(|parameter| bounds.get(parameter))
                        .cloned()
                };
                let owner = trait_name.as_ref().map(|owner| {
                    self.expand(
                        &Type::Named {
                            name: owner.clone(),
                            arguments: children(trait_arguments, visiting),
                        },
                        module,
                        visiting,
                    )
                });
                if let Some(assumptions) = assumptions {
                    let assumptions = assumptions
                        .iter()
                        .map(|bound| self.expand(bound, module, visiting))
                        .collect::<Vec<_>>();
                    let candidates =
                        self.bound_projection_owners(base, &assumptions, owner.as_ref(), name);
                    let base = if candidates.len() == 1 {
                        child(base, visiting)
                    } else {
                        Box::new(Type::BoundVariable {
                            name: parameter.expect("generic projection").clone(),
                            bounds: assumptions,
                        })
                    };
                    let selected = candidates
                        .first()
                        .filter(|_| candidates.len() == 1)
                        .cloned()
                        .or(owner)
                        .map(|required| self.trait_instance(&base, &required).unwrap_or(required));
                    let (trait_name, trait_arguments) = match selected {
                        Some(Type::Named { name, arguments }) => (Some(name), arguments),
                        _ => (None, Vec::new()),
                    };
                    return Type::Associated {
                        base,
                        trait_name,
                        trait_arguments,
                        name: name.clone(),
                        arguments: children(arguments, visiting),
                    };
                }
                let (trait_name, trait_arguments) = match owner {
                    Some(Type::Named { name, arguments }) => (Some(name), arguments),
                    _ => (None, Vec::new()),
                };
                Type::Associated {
                    base: child(base, visiting),
                    trait_name,
                    trait_arguments,
                    name: name.clone(),
                    arguments: children(arguments, visiting),
                }
            }
            Type::Named { name, arguments } => {
                if let Some((base, item)) = name.rsplit_once("::")
                    && bounds.contains_key(base)
                {
                    return self.qualify_projections_inner(
                        &Type::Associated {
                            base: Box::new(Type::Variable(base.to_owned())),
                            trait_name: None,
                            trait_arguments: Vec::new(),
                            name: item.to_owned(),
                            arguments: arguments.clone(),
                        },
                        bounds,
                        module,
                        visiting,
                    );
                }
                Type::Named {
                    name: name.clone(),
                    arguments: children(arguments, visiting),
                }
            }
            Type::ConstrainedTrait {
                name,
                arguments,
                bindings,
            } => Type::ConstrainedTrait {
                name: name.clone(),
                arguments: children(arguments, visiting),
                bindings: bindings
                    .iter()
                    .map(|(item, ty)| {
                        (
                            item.clone(),
                            self.qualify_projections_inner(ty, bounds, module, visiting),
                        )
                    })
                    .collect(),
            },
            Type::Option(inner) => Type::Option(child(inner, visiting)),
            Type::Result(ok, error) => Type::Result(child(ok, visiting), child(error, visiting)),
            Type::Tuple(items) => Type::Tuple(children(items, visiting)),
            Type::Slice(inner) => Type::Slice(child(inner, visiting)),
            Type::Array { element, length } => Type::Array {
                element: child(element, visiting),
                length: *length,
            },
            Type::ArrayParameter { element, length } => Type::ArrayParameter {
                element: child(element, visiting),
                length: length.clone(),
            },
            Type::Reference { inner, mutable } => Type::Reference {
                inner: child(inner, visiting),
                mutable: *mutable,
            },
            Type::Function {
                parameters,
                return_type,
            } => Type::Function {
                parameters: parameters.as_ref().map(|types| children(types, visiting)),
                return_type: child(return_type, visiting),
            },
            _ => ty.clone(),
        }
    }

    pub(super) fn bound_projection_owners(
        &self,
        target: &Type,
        bounds: &[Type],
        owner: Option<&Type>,
        item: &str,
    ) -> Vec<Type> {
        let mut candidates = HashSet::new();
        if let Some(owner) = owner {
            let constrained = match target {
                Type::Variable(name) | Type::BoundVariable { name, .. } => Type::BoundVariable {
                    name: name.clone(),
                    bounds: bounds.to_vec(),
                },
                target => target.clone(),
            };
            if self.implementations.iter().any(|declaration| {
                declaration.builtin_id.is_some()
                    && declaration
                        .associated_types
                        .iter()
                        .any(|associated| associated.name == item)
                    && self
                        .implementation_bindings(declaration, &constrained, Some(owner))
                        .is_some()
            }) {
                candidates.insert(owner.clone());
            }
        }
        for bound in self.trait_ancestors(target, bounds) {
            let Type::Named { name, arguments } = bound else {
                continue;
            };
            if let Some(declaration) = self.traits.get(&name) {
                if declaration
                    .associated_types
                    .iter()
                    .any(|associated| associated.name == item)
                    && owner.is_none_or(|owner| {
                        owner
                            == &Type::Named {
                                name: name.clone(),
                                arguments: arguments.clone(),
                            }
                    })
                {
                    candidates.insert(Type::Named {
                        name: name.clone(),
                        arguments: arguments.clone(),
                    });
                }
            } else if let Some(declaration) =
                crate::standard_library::builtin_trait_name(&name).and_then(rils_builtins::builtin)
            {
                if declaration.members.iter().any(|member| {
                    member.name == item
                        && member.kind == rils_builtins::BuiltinMemberKind::AssociatedType
                }) && owner.is_none_or(|owner| {
                    matches!(owner, Type::Named { name: owner_name, arguments: owner_arguments }
                        if owner_arguments == &arguments && (owner_name == &name || crate::standard_library::builtin_trait_name(owner_name) == Some(declaration.path)))
                }) {
                    candidates.insert(Type::Named { name: declaration.path.to_owned(), arguments });
                }
            }
        }
        let mut candidates = candidates.into_iter().collect::<Vec<_>>();
        candidates.sort();
        candidates
    }
}
