//! Walk declared supertraits once, preserving the identity of each member owner.
use super::*;

impl DeclarationTypeResolver {
    /// Instance-specific receiver methods supplied by a type parameter's bounds.
    pub fn bound_methods(&self, target: &Type) -> Vec<(Type, String, Type)> {
        let Type::BoundVariable { bounds, .. } = target else {
            return Vec::new();
        };
        let mut result = self.builtin_impl_members(target);
        for owner in self.trait_ancestors(target, bounds) {
            let Type::Named { name, .. } = &owner else {
                continue;
            };
            let source = self.traits.get(name);
            let names = if let Some(source) = source {
                source
                    .methods
                    .iter()
                    .filter(|method| method.parameters.first().is_some_and(|p| p.name == "self"))
                    .map(|method| method.name.clone())
                    .collect::<Vec<_>>()
            } else if let Some(declaration) =
                crate::standard_library::builtin_trait_name(name).and_then(rils_builtins::builtin)
            {
                declaration
                    .members
                    .iter()
                    .filter(|member| member.receiver.is_some())
                    .map(|member| member.name.to_owned())
                    .collect()
            } else {
                continue;
            };
            for name in names {
                let Some(mut signature) = self.trait_member_type(&owner, target, &name) else {
                    continue;
                };
                if source.is_some()
                    && let Type::Function {
                        parameters: Some(parameters),
                        ..
                    } = &mut signature
                {
                    parameters.remove(0);
                }
                result.push((owner.clone(), name, signature));
            }
        }
        result
    }

    /// Instantiate direct parent obligations with this receiver and trait's arguments.
    pub fn trait_supertraits(&self, target: &Type, required: &Type) -> Vec<Type> {
        let (name, arguments) = match self.trait_instance(target, required) {
            Some(Type::Named { name, arguments })
            | Some(Type::ConstrainedTrait {
                name, arguments, ..
            }) => (name, arguments),
            _ => return Vec::new(),
        };
        let (parameters, bounds) = if let Some(declaration) = self.traits.get(&name) {
            (&declaration.parameters, &declaration.bounds)
        } else if let Some(contract) = super::traits::builtin_trait_contract(&name) {
            (&contract.parameters, &contract.bounds)
        } else {
            return Vec::new();
        };
        let module = name.rsplit_once("::").map_or_else(Vec::new, |(module, _)| {
            module.split("::").map(str::to_owned).collect()
        });
        let mut bindings = parameters
            .iter()
            .map(|p| p.name.clone())
            .zip(arguments)
            .collect::<HashMap<_, _>>();
        bindings.insert("Self".into(), target.clone());
        bounds
            .iter()
            .map(|parent| self.resolve(parent, &module).substitute(&bindings))
            .collect()
    }

    pub(super) fn trait_ancestors(&self, target: &Type, bounds: &[Type]) -> Vec<Type> {
        let mut visited = HashSet::new();
        let mut pending = bounds
            .iter()
            .cloned()
            .map(|bound| (bound, HashSet::new()))
            .collect::<Vec<_>>();
        while let Some((bound, mut path)) = pending.pop() {
            let base = match &bound {
                Type::Named { .. } => bound,
                Type::ConstrainedTrait {
                    name, arguments, ..
                } => Type::Named {
                    name: name.clone(),
                    arguments: arguments.clone(),
                },
                _ => continue,
            };
            let Type::Named { name, .. } = &base else {
                unreachable!()
            };
            let canonical = self
                .path(name, &[], &mut HashSet::new())
                .unwrap_or_else(|| name.clone());
            // Bounds must name traits. Expanding a recursive type alias here
            // would restart projection resolution with a fresh recursion guard.
            if !self.traits.contains_key(&canonical)
                && super::traits::builtin_trait_contract(&canonical).is_none()
            {
                continue;
            }
            let bound = self
                .trait_instance(target, &base)
                .unwrap_or_else(|| self.resolve_canonical(&base));
            // A generic cycle can keep growing its arguments without repeating
            // an identical instance. Stop revisiting a declaration on this path.
            if let Type::Named { name, .. } = &bound
                && !path.insert(name.clone())
            {
                continue;
            }
            if !visited.insert(bound.clone()) {
                continue;
            }
            pending.extend(
                self.trait_supertraits(target, &bound)
                    .into_iter()
                    .map(|parent| (parent, path.clone())),
            );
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
        self.trait_ancestors(target, bounds)
            .into_iter()
            .filter_map(|owner| {
                self.trait_member_type(&owner, target, member)
                    .map(|signature| (owner, signature))
            })
            .collect()
    }
}
