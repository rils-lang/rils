//! Finite, source-location-independent evidence used by deferred layout domains.
use super::*;

#[derive(PartialEq, Eq)]
pub struct LayoutTraitContract {
    implementations: Vec<Implementation>,
    traits: HashMap<String, Trait>,
}
#[derive(PartialEq, Eq)]
struct Implementation {
    target: Type,
    required: Type,
    parameters: Vec<Parameter>,
    associated: Vec<Associated>,
    fields: Vec<Type>,
    derived: bool,
}
#[derive(PartialEq, Eq)]
struct Trait {
    parameters: Vec<Parameter>,
    associated: Vec<Associated>,
    bounds: Vec<Type>,
}
#[derive(PartialEq, Eq)]
struct Parameter {
    name: String,
    constant: bool,
    bounds: Vec<Type>,
    default: Option<Type>,
}
#[derive(PartialEq, Eq)]
struct Associated {
    name: String,
    parameters: Vec<Parameter>,
    value: Option<Type>,
}

impl DeclarationTypeResolver {
    /// Preserve predicates instead of probing a finite list of generic instances.
    /// Include blanket implementations because they may match future descendants.
    pub fn layout_trait_contract(&self, owners: &HashSet<String>) -> LayoutTraitContract {
        let implementations: Vec<_> = self
            .implementations
            .iter()
            .map(|implementation| {
                let target = self.resolve(&implementation.target, &implementation.module);
                Implementation {
                    target,
                    required: self.resolve(&implementation.trait_type, &implementation.module),
                    parameters: self
                        .contract_parameters(&implementation.parameters, &implementation.module),
                    associated: self.contract_associated(
                        &implementation.associated_types,
                        &implementation.module,
                    ),
                    fields: implementation
                        .field_traits
                        .iter()
                        .map(|ty| self.resolve(ty, &implementation.module))
                        .collect(),
                    derived: implementation.derive_origin.is_some(),
                }
            })
            .collect();
        let traits = self
            .traits
            .iter()
            .map(|(name, declaration)| {
                let module = name
                    .rsplit_once("::")
                    .map(|(module, _)| module.split("::").map(str::to_owned).collect::<Vec<_>>())
                    .unwrap_or_default();
                (
                    name.clone(),
                    Trait {
                        parameters: self.contract_parameters(&declaration.parameters, &module),
                        associated: self
                            .contract_associated(&declaration.associated_types, &module),
                        bounds: declaration
                            .bounds
                            .iter()
                            .map(|ty| self.resolve(ty, &module))
                            .collect(),
                    },
                )
            })
            .collect();
        let mut traits: HashMap<_, _> = traits;
        let mut needed = owners.clone();
        loop {
            let count = needed.len();
            for implementation in &implementations {
                if matches!(&implementation.target, Type::Named { name, .. } if !needed.contains(name))
                {
                    continue;
                }
                collect_names(&implementation.target, &mut needed);
                collect_names(&implementation.required, &mut needed);
                for ty in &implementation.fields {
                    collect_names(ty, &mut needed);
                }
                collect_parameters(&implementation.parameters, &mut needed);
                collect_associated(&implementation.associated, &mut needed);
            }
            for (name, declaration) in &traits {
                if !needed.contains(name) {
                    continue;
                }
                for bound in &declaration.bounds {
                    collect_names(bound, &mut needed);
                }
                collect_parameters(&declaration.parameters, &mut needed);
                collect_associated(&declaration.associated, &mut needed);
            }
            if count == needed.len() {
                break;
            }
        }
        let implementations = implementations.into_iter().filter(|implementation| {
            !matches!(&implementation.target, Type::Named { name, .. } if !needed.contains(name))
        }).collect();
        traits.retain(|name, _| needed.contains(name));
        LayoutTraitContract {
            implementations,
            traits,
        }
    }

    fn contract_parameters(
        &self,
        parameters: &[crate::ast::GenericParameter],
        module: &[String],
    ) -> Vec<Parameter> {
        parameters
            .iter()
            .map(|parameter| Parameter {
                name: parameter.name.clone(),
                constant: parameter.is_const,
                bounds: parameter
                    .bounds
                    .iter()
                    .map(|ty| self.resolve(ty, module))
                    .collect(),
                default: parameter
                    .default
                    .as_ref()
                    .map(|ty| self.resolve(ty, module)),
            })
            .collect()
    }
    fn contract_associated(
        &self,
        associated: &[crate::ast::AssociatedType],
        module: &[String],
    ) -> Vec<Associated> {
        associated
            .iter()
            .map(|item| Associated {
                name: item.name.clone(),
                parameters: self.contract_parameters(&item.generic_parameters, module),
                value: item.value.as_ref().map(|ty| self.resolve(ty, module)),
            })
            .collect()
    }
}

fn collect_names(ty: &Type, names: &mut HashSet<String>) {
    match ty {
        Type::Named { name, arguments } => {
            names.insert(name.clone());
            for ty in arguments {
                collect_names(ty, names);
            }
        }
        Type::Tuple(types) | Type::BoundVariable { bounds: types, .. } => {
            for ty in types {
                collect_names(ty, names);
            }
        }
        Type::Array { element, .. }
        | Type::ArrayParameter { element, .. }
        | Type::Slice(element)
        | Type::Reference { inner: element, .. }
        | Type::Option(element) => collect_names(element, names),
        Type::Result(ok, error) => {
            collect_names(ok, names);
            collect_names(error, names);
        }
        Type::Function {
            parameters,
            return_type,
        } => {
            for ty in parameters.iter().flatten() {
                collect_names(ty, names);
            }
            collect_names(return_type, names);
        }
        Type::Associated {
            base,
            trait_name,
            trait_arguments,
            arguments,
            ..
        } => {
            names.extend(trait_name.iter().cloned());
            collect_names(base, names);
            for ty in trait_arguments.iter().chain(arguments) {
                collect_names(ty, names);
            }
        }
        _ => {}
    }
}

fn collect_parameters(parameters: &[Parameter], names: &mut HashSet<String>) {
    for parameter in parameters {
        for bound in &parameter.bounds {
            collect_names(bound, names);
        }
        if let Some(default) = &parameter.default {
            collect_names(default, names);
        }
    }
}
fn collect_associated(associated: &[Associated], names: &mut HashSet<String>) {
    for item in associated {
        collect_parameters(&item.parameters, names);
        if let Some(value) = &item.value {
            collect_names(value, names);
        }
    }
}
