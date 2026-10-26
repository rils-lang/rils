//! Walk declared supertraits once, preserving the identity of each member owner.
use super::*;

impl DeclarationTypeResolver {
    pub(super) fn trait_ancestors(&self, bounds: &[Type]) -> Vec<Type> {
        let mut visited = HashSet::new();
        let mut pending = bounds.to_vec();
        while let Some(bound) = pending.pop() {
            if !visited.insert(bound.clone()) {
                continue;
            }
            let Type::Named { name, arguments } = &bound else {
                continue;
            };
            if let Some(declaration) = self.traits.get(name) {
                if declaration.parameters.len() != arguments.len() {
                    continue;
                }
                let module = name.rsplit_once("::").map_or_else(Vec::new, |(module, _)| {
                    module.split("::").map(str::to_owned).collect()
                });
                let bindings = declaration
                    .parameters
                    .iter()
                    .map(|p| p.name.clone())
                    .zip(arguments.iter().cloned())
                    .collect();
                pending.extend(declaration.bounds.iter().map(|parent| {
                    self.resolve(&Type::named(parent), &module)
                        .substitute(&bindings)
                }));
            } else if let Some(declaration) =
                crate::standard_library::builtin_trait_name(name).and_then(rils_builtins::builtin)
            {
                pending.extend(
                    declaration
                        .supertraits
                        .iter()
                        .map(|parent| Type::named(*parent)),
                );
            }
        }
        let mut result = visited.into_iter().collect::<Vec<_>>();
        result.sort_by_key(Type::to_string);
        result
    }

    /// Each candidate carries its declaring trait, even when reached through
    /// several bounds. Equal signatures from different traits remain ambiguous.
    pub fn bound_member_candidates(
        &self,
        bounds: &[Type],
        target: &Type,
        member: &str,
    ) -> Vec<(Type, Type)> {
        self.trait_ancestors(bounds)
            .into_iter()
            .filter_map(|owner| {
                self.trait_member_type(&owner, target, member)
                    .map(|signature| (owner, signature))
            })
            .collect()
    }
}
