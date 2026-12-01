//! Infer omitted alias parameters only in associated-item paths.
use super::*;

impl DeclarationTypeResolver {
    /// Expand a bare generic alias using inference variables while preserving
    /// its fixed arguments. Declared defaults remain fixed in alias paths.
    pub fn associated_owner(&self, ty: &Type, module: &[String]) -> Type {
        if let Type::Named { name, arguments } = ty
            && arguments.is_empty()
            && let Some(path) = self.path(name, module, &mut HashSet::new())
            && let Some(alias) = self.aliases.get(&path)
        {
            let required = self
                .type_parameter_range(&path, &[])
                .map_or(alias.parameters.len(), |(minimum, _)| minimum);
            return self.resolve(
                &Type::Named {
                    name: path.clone(),
                    arguments: alias
                        .parameters
                        .iter()
                        .take(required)
                        .map(|parameter| Type::Variable(format!("#alias:{path}:{parameter}")))
                        .collect(),
                },
                module,
            );
        }
        if let Type::Named { name, arguments } = ty
            && arguments.is_empty()
            && let Some(path) = self.path(name, module, &mut HashSet::new())
            && !self.traits.contains_key(&path)
            && let Some(declaration) = self.type_parameters.get(&path)
            && declaration
                .parameters
                .iter()
                .any(|parameter| parameter.default.is_some())
        {
            return Type::Named {
                name: path,
                arguments: declaration
                    .parameters
                    .iter()
                    .map(|parameter| Type::Variable(format!("#owner:{name}:{}", parameter.name)))
                    .collect(),
            };
        }
        self.resolve(ty, module)
    }
}
