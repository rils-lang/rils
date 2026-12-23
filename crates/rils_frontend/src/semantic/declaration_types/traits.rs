//! Trait queries over canonical source declarations and the shared builtin table.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct TraitDeclaration {
    pub parameters: Vec<crate::ast::GenericParameter>,
    pub methods: Vec<crate::ast::TraitMethod>,
    pub associated_types: Vec<crate::ast::AssociatedType>,
    pub bounds: Vec<Type>,
}

impl DeclarationTypeResolver {
    /// Whether a trait method has an explicit receiver and the trait has no
    /// type parameters that would need inference from the remaining arguments.
    pub fn is_nongeneric_trait_receiver(&self, required: &Type, member: &str) -> bool {
        let Type::Named { name, arguments } = self.resolve_canonical(required) else {
            return false;
        };
        if !arguments.is_empty()
            || !self
                .trait_parameters(&name)
                .is_some_and(|parameters| parameters.is_empty())
        {
            return false;
        }
        if let Some(declaration) = self.traits.get(&name) {
            return declaration
                .methods
                .iter()
                .find(|method| method.name == member)
                .and_then(|method| method.parameters.first())
                .is_some_and(|parameter| parameter.name == "self");
        }
        crate::standard_library::builtin_trait_name(&name)
            .and_then(|name| rils_builtins::builtin_member(name, member))
            .is_some_and(|method| method.receiver.is_some())
    }

    pub fn trait_parameters(&self, name: &str) -> Option<Vec<crate::ast::GenericParameter>> {
        self.traits
            .get(name)
            .map(|declaration| declaration.parameters.clone())
            .or_else(|| builtin_trait_parameters(name).map(<[_]>::to_vec))
    }
    pub(super) fn builtin_trait_implementation(
        &self,
        target: &Type,
        required: &Type,
    ) -> Option<(
        &'static rils_builtins::BuiltinTraitImpl,
        HashMap<&'static str, Type>,
    )> {
        let Type::Named { name, .. } = required else {
            return None;
        };
        let trait_name = crate::standard_library::builtin_trait_name(name)?;
        let (owner, self_type, generics) = crate::standard_library::builtin_owner(target)?;
        let declaration = rils_builtins::builtin(owner)?;
        if !crate::standard_library::builtin_instance_supported(declaration, target) {
            return None;
        }
        declaration.trait_impls.iter().find_map(|implementation| {
            if implementation.trait_name != trait_name {
                return None;
            }
            if declaration
                .members
                .iter()
                .filter(|member| member.trait_name == Some(trait_name))
                .any(|member| {
                    !crate::standard_library::builtin_member_receiver_available(target, member)
                })
            {
                return None;
            }
            let arguments = implementation
                .trait_arguments
                .iter()
                .map(|argument| {
                    crate::standard_library::resolve_member_pattern(
                        *argument, &self_type, &generics,
                    )
                })
                .collect();
            let declared = Type::Named {
                name: trait_name.into(),
                arguments,
            };
            let declared = self.trait_instance(target, &declared).unwrap_or(declared);
            (declared == *required).then(|| (implementation, generics.clone()))
        })
    }
    pub fn type_parameter_range(&self, name: &str, module: &[String]) -> Option<(usize, usize)> {
        let path = self.path(name, module, &mut HashSet::new())?;
        let parameters = self
            .type_parameters
            .get(&path)
            .map(|declaration| declaration.parameters.as_slice())
            .or_else(|| builtin_trait_parameters(&path));
        if let Some(parameters) = parameters {
            return Some((
                parameters
                    .iter()
                    .filter(|parameter| parameter.default.is_none())
                    .count(),
                parameters.len(),
            ));
        }
        self.type_parameter_count(name, module)
            .map(|count| (count, count))
    }

    /// Complete omitted trait arguments from their declaration, substituting Self
    /// and any earlier type parameters in each default.
    pub fn trait_instance(&self, target: &Type, required: &Type) -> Option<Type> {
        let (name, arguments, bindings) = match self.resolve_canonical(required) {
            Type::Named { name, arguments } => (name, arguments, None),
            Type::ConstrainedTrait {
                name,
                arguments,
                bindings,
            } => (name, arguments, Some(bindings)),
            _ => return None,
        };
        let parameters = if let Some(declaration) = self.traits.get(&name) {
            declaration.parameters.clone()
        } else {
            builtin_trait_parameters(&name)?.to_vec()
        };
        if arguments.len() > parameters.len() {
            return None;
        }
        let result =
            self.complete_type_arguments(&name, arguments, Some(target), &mut HashSet::new());
        if result.len() != parameters.len() {
            return None;
        }
        Some(match bindings {
            Some(bindings) => Type::ConstrainedTrait {
                name,
                arguments: result,
                bindings,
            },
            None => Type::Named {
                name,
                arguments: result,
            },
        })
    }

    pub fn trait_member(&self, trait_name: &str, target: &Type, member: &str) -> Option<Type> {
        self.trait_member_type(&Type::named(trait_name), target, member)
    }

    pub fn trait_member_type(&self, required: &Type, target: &Type, member: &str) -> Option<Type> {
        self.instantiated_trait_member(required, target, member, &HashMap::new())
    }

    pub(super) fn instantiated_trait_member(
        &self,
        required: &Type,
        target: &Type,
        member: &str,
        method_bindings: &HashMap<String, Type>,
    ) -> Option<Type> {
        let (trait_name, arguments) = match required {
            Type::Named { name, arguments }
            | Type::ConstrainedTrait {
                name, arguments, ..
            } => (name, arguments),
            _ => return None,
        };
        if let Some(declaration) = self.traits.get(trait_name) {
            if declaration.parameters.len() != arguments.len() {
                return None;
            }
            let method = declaration
                .methods
                .iter()
                .find(|method| method.name == member)?;
            let module = trait_name
                .split("::")
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let module = &module[..module.len() - 1];
            let mut bindings = HashMap::from([("Self".into(), target.clone())]);
            bindings.extend(
                declaration
                    .parameters
                    .iter()
                    .map(|p| p.name.clone())
                    .zip(arguments.iter().cloned()),
            );
            bindings.extend(method_bindings.clone());
            return Some(Type::function(
                method
                    .parameters
                    .iter()
                    .map(|parameter| {
                        let ty = parameter.type_annotation.clone().unwrap_or_else(|| {
                            if parameter.name == "self" {
                                Type::Variable("Self".into())
                            } else {
                                Type::Unknown
                            }
                        });
                        crate::trait_defaults::resolve_associated_type(
                            self.resolve(
                                &self.qualify_projections(
                                    &ty,
                                    &HashMap::from([("Self".to_owned(), vec![required.clone()])]),
                                    module,
                                ),
                                module,
                            ),
                            target,
                            trait_name,
                            &[],
                        )
                        .substitute(&bindings)
                    })
                    .collect(),
                crate::trait_defaults::resolve_associated_type(
                    self.resolve(
                        &self.qualify_projections(
                            method.return_type.as_ref().unwrap_or(&Type::Unit),
                            &HashMap::from([("Self".to_owned(), vec![required.clone()])]),
                            module,
                        ),
                        module,
                    ),
                    target,
                    trait_name,
                    &[],
                )
                .substitute(&bindings),
            ));
        }
        let name = crate::standard_library::builtin_trait_name(trait_name)?;
        let declaration = rils_builtins::builtin(name)?;
        let method = declaration.member(member)?;
        let signature = method.signature?;
        let arguments = match self.trait_instance(target, required)? {
            Type::Named { arguments, .. } | Type::ConstrainedTrait { arguments, .. } => arguments,
            _ => return None,
        };
        let mut generics = declaration
            .type_parameters
            .iter()
            .copied()
            .zip(arguments)
            .collect::<HashMap<_, _>>();
        generics.extend(method.type_parameters.iter().map(|name| {
            (
                *name,
                method_bindings
                    .get(*name)
                    .cloned()
                    .unwrap_or_else(|| Type::Variable((*name).into())),
            )
        }));
        if name == "Iterator"
            && matches!(member, "copied" | "cloned")
            && !method_bindings.contains_key("T")
            && let Some(inner) =
                crate::standard_library::iterator_copied_or_cloned_item(self, target, member)
        {
            generics.insert("T", inner);
        }
        let resolve =
            |pattern| crate::standard_library::resolve_member_pattern(pattern, target, &generics);
        Some(self.resolve_canonical(&Type::function(
            signature.parameters.iter().copied().map(resolve).collect(),
            resolve(signature.result),
        )))
    }
}

pub(super) fn builtin_trait_parameters(
    name: &str,
) -> Option<&'static [crate::ast::GenericParameter]> {
    builtin_trait_contract(name).map(|contract| contract.parameters.as_slice())
}

pub(super) fn builtin_trait_contract(name: &str) -> Option<&'static TraitDeclaration> {
    static CONTRACTS: std::sync::OnceLock<HashMap<String, TraitDeclaration>> =
        std::sync::OnceLock::new();
    let contracts = CONTRACTS.get_or_init(|| {
        rils_builtins::BUILTINS
            .iter()
            .filter_map(|builtin| {
                if builtin.kind != rils_builtins::BuiltinKind::Trait {
                    return None;
                }
                let source = builtin.source?;
                let program =
                    rils_syntax::parser::parse_builtin_declarations(rils_syntax::lex(source).ok()?)
                        .ok()?;
                let contract =
                    program
                        .statements
                        .into_iter()
                        .find_map(|statement| match statement {
                            crate::ast::Stmt::Trait {
                                generic_parameters,
                                bounds,
                                methods,
                                associated_types,
                                ..
                            } => Some(TraitDeclaration {
                                parameters: generic_parameters,
                                bounds,
                                methods,
                                associated_types,
                            }),
                            _ => None,
                        })?;
                Some((builtin.path.to_owned(), contract))
            })
            .collect()
    });
    contracts.get(crate::standard_library::builtin_trait_name(name)?)
}
