//! Infer omitted alias parameters only in associated-item paths.
use super::*;

impl DeclarationTypeResolver {
    /// Expand a bare generic alias using inference variables while preserving
    /// its fixed arguments. Ordinary type annotations still require full arity.
    pub fn associated_owner(&self, ty: &Type, module: &[String]) -> Type {
        if let Type::Named { name, arguments } = ty
            && arguments.is_empty()
            && let Some(path) = self.path(name, module, &mut HashSet::new())
            && let Some(alias) = self.aliases.get(&path)
        {
            return self.resolve(
                &Type::Named {
                    name: path.clone(),
                    arguments: alias
                        .parameters
                        .iter()
                        .map(|parameter| Type::Variable(format!("#alias:{path}:{parameter}")))
                        .collect(),
                },
                module,
            );
        }
        self.resolve(ty, module)
    }
}
