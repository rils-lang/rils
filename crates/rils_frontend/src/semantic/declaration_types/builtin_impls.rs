//! Standard-library templates enter the ordinary implementation query.
use super::*;

impl Default for DeclarationTypeResolver {
    fn default() -> Self {
        Self {
            identities: crate::database::DeclarationIdentities::default(),
            exports: Default::default(),
            copy_types: Default::default(),
            inline_layouts: Default::default(),
            types: Default::default(),
            type_parameters: Default::default(),
            exposed_types: Default::default(),
            aliases: Default::default(),
            imports: Default::default(),
            globs: Default::default(),
            private_paths: Default::default(),
            file_modules: Default::default(),
            data: Default::default(),
            module_lets: Default::default(),
            functions: Default::default(),
            function_definitions: Default::default(),
            traits: Default::default(),
            inherent_methods: Default::default(),
            fields: Default::default(),
            source_variants: Default::default(),
            packages: Default::default(),
            host_types: Default::default(),
            host_flags: Default::default(),
            symbols: Default::default(),
            external_symbols: Default::default(),
            implementations: crate::builtin_impls()
                .iter()
                .map(|implementation| obligations::ImplementationDeclaration {
                    builtin_id: Some(implementation.id),
                    method_locations: HashMap::new(),
                    method_parameters: HashMap::new(),
                    target: implementation.target.clone(),
                    trait_type: implementation.trait_type.clone(),
                    parameters: implementation.generic_parameters.clone(),
                    associated_types: implementation.associated_types.clone(),
                    methods: implementation
                        .methods
                        .iter()
                        .map(|method| method.name.clone())
                        .collect(),
                    field_traits: Vec::new(),
                    derive_origin: None,
                    module: implementation.module.clone(),
                })
                .collect(),
        }
    }
}

impl DeclarationTypeResolver {
    pub fn builtin_impl_members(&self, target: &Type) -> Vec<(Type, String, Type)> {
        let mut members = Vec::new();
        for implementation in crate::builtin_impls() {
            for method in &implementation.methods {
                if self
                    .builtin_impl_method(target, None, &method.name)
                    .is_none_or(|(id, _)| id != implementation.id)
                {
                    continue;
                }
                let Some(method) =
                    crate::specialize_builtin_impl(implementation.id, target, &method.name)
                else {
                    continue;
                };
                let Some(required) = crate::builtin_impl_trait(implementation.id, target) else {
                    continue;
                };
                let signature = Type::function(
                    method
                        .parameters
                        .iter()
                        .skip(1)
                        .map(|parameter| parameter.type_annotation.clone().unwrap_or(Type::Unknown))
                        .collect(),
                    method.return_type.unwrap_or(Type::Unit),
                );
                members.push((
                    self.resolve_canonical(&required),
                    method.name,
                    self.resolve_canonical(&signature),
                ));
            }
        }
        members
    }

    pub fn builtin_impl_method(
        &self,
        target: &Type,
        required: Option<&Type>,
        member: &str,
    ) -> Option<(&'static str, rils_builtins::ReceiverMode)> {
        if !crate::builtin_impls().iter().any(|implementation| {
            implementation
                .methods
                .iter()
                .any(|method| method.name == member)
        }) {
            return None;
        }
        let target = self.resolve_canonical(target);
        let required = required.map(|required| self.resolve_canonical(required));
        if required.is_none() {
            if self.has_field(&target, member) || self.has_inherent_method(&target, member) {
                return None;
            }
            let candidates = self.member_candidates(&target, member)?;
            let applicable = candidates
                .iter()
                .filter(|(_, result)| *result == TraitObligation::Satisfied)
                .count();
            if applicable != 1 {
                return None;
            }
        }
        let mut matches = self.implementations.iter().filter_map(|declaration| {
            let id = declaration.builtin_id?;
            if !declaration.methods.iter().any(|method| method == member) {
                return None;
            }
            self.implementation_bindings(declaration, &target, required.as_ref())?;
            let method = crate::builtin_impls()
                .iter()
                .find(|implementation| implementation.id == id)?
                .methods
                .iter()
                .find(|method| method.name == member)?;
            Some((id, crate::builtin_impls::receiver_mode(method)?))
        });
        let result = matches.next()?;
        matches.next().is_none().then_some(result)
    }
}
