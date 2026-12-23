//! Declaration-site defaults, shared by annotations, aliases and trait instances.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct TypeParameters {
    pub parameters: Vec<crate::ast::GenericParameter>,
    pub module: Vec<String>,
}

impl DeclarationTypeResolver {
    pub fn type_parameter_names(&self, name: &str) -> Option<Vec<&str>> {
        self.type_parameters.get(name).map(|declaration| {
            declaration
                .parameters
                .iter()
                .map(|parameter| parameter.name.as_str())
                .collect()
        })
    }

    pub(crate) fn declared_type_parameters(
        &self,
        name: &str,
    ) -> Option<(&[crate::ast::GenericParameter], &[String])> {
        self.type_parameters.get(name).map(|declaration| {
            (
                declaration.parameters.as_slice(),
                declaration.module.as_slice(),
            )
        })
    }

    pub(crate) fn resolve_type_path(&self, name: &str, module: &[String]) -> Option<String> {
        self.normalized_path(name, Some(module))
    }

    pub(crate) fn declared_alias(&self, canonical: &str) -> Option<(&Type, &[String])> {
        self.aliases
            .get(canonical)
            .map(|alias| (&alias.target, alias.module.as_slice()))
    }

    /// A resolved variant owner must not be rebound through a caller's imports.
    pub(crate) fn canonical_constructor_type(&self, name: &str, arguments: Vec<Type>) -> Type {
        let arguments = if arguments.is_empty() && !self.aliases.contains_key(name) {
            let count = self
                .type_parameters
                .get(name)
                .map(|parameters| parameters.parameters.len())
                .or_else(|| {
                    crate::standard_library::builtin_named_declaration(name)
                        .map(|declaration| declaration.type_parameters.len())
                })
                .unwrap_or(0);
            vec![Type::Unknown; count]
        } else {
            arguments
        };
        self.resolve_canonical(&Type::Named {
            name: name.into(),
            arguments,
        })
    }

    pub(super) fn complete_type_arguments(
        &self,
        name: &str,
        mut arguments: Vec<Type>,
        self_type: Option<&Type>,
        visiting: &mut HashSet<String>,
    ) -> Vec<Type> {
        let (parameters, module) = match self.type_parameters.get(name) {
            Some(declaration) => (
                declaration.parameters.as_slice(),
                declaration.module.as_slice(),
            ),
            None => match traits::builtin_trait_parameters(name) {
                Some(parameters) => (parameters, &[][..]),
                None => return arguments,
            },
        };
        let mut bindings: HashMap<_, _> = parameters
            .iter()
            .zip(&arguments)
            .map(|(parameter, argument)| (parameter.name.clone(), argument.clone()))
            .collect();
        if let Some(target) = self_type {
            bindings.insert("Self".into(), target.clone());
        }
        let bounds = parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
            .collect();
        for parameter in parameters.iter().skip(arguments.len()) {
            let Some(default) = &parameter.default else {
                break;
            };
            let key = format!("default:{name}:{}", parameter.name);
            if !visiting.insert(key.clone()) {
                break;
            }
            // Qualify before substituting: caller arguments already have identities.
            let default = self.qualify_projections_inner(default, &bounds, module, visiting);
            let default = self.expand(&default, module, visiting);
            let default = self.expand_canonical(&default.substitute(&bindings), visiting);
            visiting.remove(&key);
            bindings.insert(parameter.name.clone(), default.clone());
            arguments.push(default);
        }
        arguments
    }

    /// Bare nominal constructors infer their parameters. Aliases retain fixed
    /// arguments and their declared defaults; explicit applications use defaults.
    pub(crate) fn constructor_type(
        &self,
        name: &str,
        arguments: &[Type],
        module: &[String],
    ) -> Type {
        let path = self
            .path(name, module, &mut HashSet::new())
            .unwrap_or_else(|| name.into());
        let arguments = if arguments.is_empty() && !self.aliases.contains_key(&path) {
            self.type_parameters
                .get(&path)
                .map(|declaration| vec![Type::Unknown; declaration.parameters.len()])
                .unwrap_or_default()
        } else {
            arguments.to_vec()
        };
        self.resolve(
            &Type::Named {
                name: path,
                arguments,
            },
            module,
        )
    }

    /// Validate the spelling before alias expansion, preserving alias bounds
    /// and detecting cycles even when an unused declaration has a bad default.
    pub(crate) fn type_application_error(&self, ty: &Type, module: &[String]) -> Option<String> {
        self.application_error(ty, Some(module), &mut HashSet::new(), &HashMap::new())
    }

    pub(crate) fn canonical_type_application_error(&self, ty: &Type) -> Option<String> {
        self.application_error(ty, None, &mut HashSet::new(), &HashMap::new())
    }

    fn application_error(
        &self,
        ty: &Type,
        module: Option<&[String]>,
        active: &mut HashSet<String>,
        outer_bindings: &HashMap<String, Type>,
    ) -> Option<String> {
        for child in type_children(ty) {
            if let Some(error) = self.application_error(child, module, active, outer_bindings) {
                return Some(error);
            }
        }
        let Type::Named { name, arguments } = ty else {
            return None;
        };
        let name = self.normalized_path(name, module)?;
        let declaration = self.type_parameters.get(&name)?;
        let parameters = &declaration.parameters;
        let minimum = parameters
            .iter()
            .filter(|parameter| parameter.default.is_none())
            .count();
        if !(minimum..=parameters.len()).contains(&arguments.len()) {
            return Some(format!(
                "`{name}` expects {minimum}..={} type arguments, found {}",
                parameters.len(),
                arguments.len()
            ));
        }
        let mut bindings: HashMap<_, _> = parameters
            .iter()
            .zip(arguments)
            .map(|(parameter, argument)| {
                (
                    parameter.name.clone(),
                    self.resolve_canonical(
                        &module
                            .map_or_else(
                                || self.resolve_canonical(argument),
                                |module| self.resolve(argument, module),
                            )
                            .substitute(outer_bindings),
                    ),
                )
            })
            .collect();
        let bounds = parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
            .collect();
        for parameter in parameters.iter().skip(arguments.len()) {
            let default = parameter.default.as_ref()?;
            let key = format!("default:{name}:{}", parameter.name);
            if !active.insert(key.clone()) {
                return Some(format!(
                    "recursive generic default for `{name}::{}`",
                    parameter.name
                ));
            }
            let error =
                self.application_error(default, Some(&declaration.module), active, &bindings);
            active.remove(&key);
            if error.is_some() {
                return error;
            }
            let default = self.qualify_projections(default, &bounds, &declaration.module);
            let default = self
                .resolve(&default, &declaration.module)
                .substitute(&bindings);
            let default = self.resolve_canonical(&default);
            bindings.insert(parameter.name.clone(), default);
        }
        for parameter in parameters {
            let actual = bindings.get(&parameter.name)?;
            if !actual.is_concrete_type() {
                continue;
            }
            for bound in &parameter.bounds {
                let required = self
                    .resolve(bound, &declaration.module)
                    .substitute(&bindings);
                if required.is_concrete_type()
                    && self.trait_obligation(actual, &required) != TraitObligation::Satisfied
                {
                    return Some(format!(
                        "type `{actual}` does not implement required trait `{required}` for `{name}::{}`",
                        parameter.name
                    ));
                }
            }
        }
        if let Some(alias) = self.aliases.get(&name) {
            let key = format!("alias:{name}");
            if active.insert(key.clone()) {
                // Validate each alias layer before erasing its declaration and
                // bounds. Only argument values cross into the defining module.
                let error =
                    self.application_error(&alias.target, Some(&alias.module), active, &bindings);
                active.remove(&key);
                return error;
            }
        }
        None
    }
}

pub(super) fn type_children(ty: &Type) -> Vec<&Type> {
    match ty {
        Type::Named { arguments, .. } | Type::Tuple(arguments) => arguments.iter().collect(),
        Type::ConstrainedTrait {
            arguments,
            bindings,
            ..
        } => arguments
            .iter()
            .chain(bindings.iter().map(|(_, ty)| ty))
            .collect(),
        Type::Option(inner)
        | Type::Slice(inner)
        | Type::Reference { inner, .. }
        | Type::Array { element: inner, .. }
        | Type::ArrayParameter { element: inner, .. } => vec![inner],
        Type::Result(ok, error) => vec![ok, error],
        Type::Function {
            parameters,
            return_type,
        } => parameters
            .iter()
            .flatten()
            .chain(std::iter::once(return_type.as_ref()))
            .collect(),
        Type::Associated {
            base,
            arguments,
            trait_arguments,
            ..
        } => std::iter::once(base.as_ref())
            .chain(trait_arguments)
            .chain(arguments)
            .collect(),
        _ => Vec::new(),
    }
}
