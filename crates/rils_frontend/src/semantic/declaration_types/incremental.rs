//! Preserve previously evaluated declarations in a long-lived Engine.
use super::*;

impl DeclarationTypeResolver {
    /// Restore the checked types of live root bindings for the next evaluation.
    pub fn set_session_binding_type(&mut self, name: &str, ty: Type) {
        if let Some(binding) = self.module_lets.get_mut(name) {
            binding.session_type = Some(ty);
        }
    }

    pub(crate) fn session_binding_type(&self, name: &str, module: &[String]) -> Option<&Type> {
        self.module_lets
            .get(&crate::exports::join_path(&module.join("::"), name))?
            .session_type
            .as_ref()
    }

    pub fn extend(&mut self, next: Self) {
        self.extend_exports(&next.exports);
        self.copy_types.extend(next.copy_types);
        self.inline_layouts.extend(next.inline_layouts);
        self.types.extend(next.types);
        self.type_parameters.extend(next.type_parameters);
        self.exposed_types.extend(next.exposed_types);
        self.aliases.extend(next.aliases);
        for (module, imports) in next.imports {
            self.imports.entry(module).or_default().extend(imports);
        }
        for (module, globs) in next.globs {
            self.globs.entry(module).or_default().extend(globs);
        }
        self.private_paths.extend(next.private_paths);
        self.module_lets
            .retain(|path, _| !next.symbols.contains_key(path));
        let reevaluate_data = !self.data.is_empty() && !next.data.is_empty();
        self.data.extend(next.data);
        self.module_lets.extend(next.module_lets);
        self.functions.extend(next.functions);
        self.function_definitions.extend(next.function_definitions);
        self.traits.extend(next.traits);
        for declaration in next.implementations {
            self.implementations.retain(|previous| {
                previous.module != declaration.module
                    || previous.target != declaration.target
                    || previous.trait_type != declaration.trait_type
            });
            self.implementations.push(declaration);
        }
        self.inherent_methods.extend(next.inherent_methods);
        self.fields.extend(next.fields);
        self.source_variants.extend(next.source_variants);
        if !next.packages.sources.is_empty() {
            self.packages = next.packages;
        }
        self.invalidate_caches();
        self.host_types.extend(next.host_types);
        self.host_flags.extend(next.host_flags);
        self.symbols.extend(next.symbols);
        if reevaluate_data {
            self.evaluate_data();
        }
    }
}
