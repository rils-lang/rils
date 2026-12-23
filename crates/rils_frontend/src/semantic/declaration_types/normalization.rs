//! Lexical lookup and normalization of resolved types are distinct operations.
use super::*;

impl DeclarationTypeResolver {
    pub(super) fn normalized_path(&self, name: &str, module: Option<&[String]>) -> Option<String> {
        if let Some(module) = module {
            return self.path(name, module, &mut HashSet::new());
        }
        // A resolved native identity must never be rebound by a source import.
        self.types
            .contains(name)
            .then(|| name.to_owned())
            .or_else(|| {
                crate::standard_library::builtin_type_name(name)
                    .or_else(|| crate::standard_library::builtin_trait_name(name))
                    .map(str::to_owned)
            })
            .or_else(|| self.path(name, &[], &mut HashSet::new()))
    }

    pub(super) fn expand(
        &self,
        ty: &Type,
        module: &[String],
        visiting: &mut HashSet<String>,
    ) -> Type {
        self.expand_type(ty, Some(module), visiting)
    }

    pub(super) fn expand_canonical(&self, ty: &Type, visiting: &mut HashSet<String>) -> Type {
        self.expand_type(ty, None, visiting)
    }

    fn expand_type(
        &self,
        ty: &Type,
        module: Option<&[String]>,
        visiting: &mut HashSet<String>,
    ) -> Type {
        if matches!(
            ty,
            Type::Unit
                | Type::Bool
                | Type::Char
                | Type::String
                | Type::Str
                | Type::Integer(_)
                | Type::Float(_)
                | Type::Unknown
        ) {
            return ty.clone();
        }
        let child = |ty: &Type, visiting: &mut HashSet<String>| {
            Box::new(self.expand_type(ty, module, visiting))
        };
        let children = |types: &[Type], visiting: &mut HashSet<String>| {
            types
                .iter()
                .map(|ty| self.expand_type(ty, module, visiting))
                .collect()
        };
        match ty {
            Type::Named { name, arguments } => {
                let arguments: Vec<Type> = children(arguments, visiting);
                if self.normalized_path(name, module).is_none()
                    && let Some((owner, member)) = name.rsplit_once("::")
                {
                    let base = self.expand_type(&Type::named(owner), module, visiting);
                    if matches!(&base, Type::Named { name, .. } if self.is_declared_type(name)) {
                        return self.expand_type(
                            &Type::Associated {
                                base: Box::new(base),
                                trait_name: None,
                                trait_arguments: Vec::new(),
                                name: member.to_owned(),
                                arguments,
                            },
                            module,
                            visiting,
                        );
                    }
                }
                let name = self
                    .normalized_path(name, module)
                    .unwrap_or_else(|| name.clone());
                let arguments = if self.type_parameters.contains_key(&name)
                    && !self.traits.contains_key(&name)
                {
                    self.complete_type_arguments(&name, arguments, None, visiting)
                } else {
                    arguments
                };
                if let Some(alias) = self.aliases.get(&name)
                    && alias.parameters.len() == arguments.len()
                    && visiting.insert(name.clone())
                {
                    // Resolve the alias body at its declaration before substituting
                    // caller arguments, which already carry their own identities.
                    let target = self.qualify_projections_inner(
                        &alias.target,
                        &alias.bounds,
                        &alias.module,
                        visiting,
                    );
                    let target = self.expand(&target, &alias.module, visiting);
                    let substitutions = alias.parameters.iter().cloned().zip(arguments).collect();
                    let result =
                        self.expand_canonical(&target.substitute(&substitutions), visiting);
                    visiting.remove(&name);
                    return result;
                }
                if !self.is_declared_type(&name)
                    && let Some(primitive) = crate::standard_library::builtin_type_name(&name)
                        .and_then(|name| Type::from_builtin_name(name, &arguments))
                {
                    return primitive;
                }
                Type::Named { name, arguments }
            }
            Type::ConstrainedTrait {
                name,
                arguments,
                bindings,
            } => {
                let arguments = children(arguments, visiting);
                let bindings = bindings
                    .iter()
                    .map(|(item, ty)| (item.clone(), self.expand_type(ty, module, visiting)))
                    .collect();
                let name = self
                    .normalized_path(name, module)
                    .unwrap_or_else(|| name.clone());
                Type::ConstrainedTrait {
                    name,
                    arguments,
                    bindings,
                }
            }
            Type::Option(item) => Type::Option(child(item, visiting)),
            Type::Result(ok, error) => Type::Result(child(ok, visiting), child(error, visiting)),
            Type::Tuple(items) => Type::Tuple(children(items, visiting)),
            Type::Slice(item) => Type::Slice(child(item, visiting)),
            Type::Array { element, length } => Type::Array {
                element: child(element, visiting),
                length: *length,
            },
            Type::ArrayParameter { element, length } => Type::ArrayParameter {
                element: child(element, visiting),
                length: length.clone(),
            },
            Type::Reference { mutable, inner } => Type::Reference {
                mutable: *mutable,
                inner: child(inner, visiting),
            },
            Type::Function {
                parameters,
                return_type,
            } => Type::Function {
                parameters: parameters.as_ref().map(|types| children(types, visiting)),
                return_type: child(return_type, visiting),
            },
            Type::Associated {
                base,
                trait_name,
                trait_arguments,
                name,
                arguments,
            } => {
                let base = self.expand_type(base, module, visiting);
                let arguments = children(arguments, visiting);
                let trait_arguments = children(trait_arguments, visiting);
                let trait_name = trait_name.as_ref().map(|name| {
                    self.normalized_path(name, module)
                        .unwrap_or_else(|| name.clone())
                });
                let projection = Type::Associated {
                    base: Box::new(base.clone()),
                    trait_name: trait_name.clone(),
                    trait_arguments: trait_arguments.clone(),
                    name: name.clone(),
                    arguments: arguments.clone(),
                };
                let key = format!("projection:{projection}");
                if visiting.insert(key.clone()) {
                    let owner = trait_name.as_ref().map(|name| {
                        let required = Type::Named {
                            name: name.clone(),
                            arguments: trait_arguments.clone(),
                        };
                        self.trait_instance(&base, &required).unwrap_or(required)
                    });
                    let resolved =
                        self.projection(&base, owner.as_ref(), name, &arguments, visiting);
                    if let Some(resolved) = resolved {
                        let result = self.expand_canonical(&resolved, visiting);
                        visiting.remove(&key);
                        return result;
                    }
                    visiting.remove(&key);
                }
                projection
            }
            Type::BoundVariable { name, bounds } => Type::BoundVariable {
                name: name.clone(),
                bounds: children(bounds, visiting),
            },
            _ => ty.clone(),
        }
    }
}
