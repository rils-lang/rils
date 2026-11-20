//! Enum imports retain a declaration, rather than becoming ordinary functions or types.
use super::*;
use crate::analysis::{ExternalModuleExport, SymbolKind};

impl DeclarationTypeResolver {
    pub(crate) fn imported_variants(
        &self,
        path: &[String],
        module: &[String],
    ) -> Vec<(String, Type)> {
        let Some(owner) = crate::exports::resolve_module_path(&self.exports, module, path) else {
            return Vec::new();
        };
        self.exports[&owner]
            .iter()
            .filter(|export| {
                export.kind == SymbolKind::Variant && export.visibility.visible_from(module)
            })
            .filter_map(|export| {
                let ty = self.variant_value_type(&format!("{owner}::{}", export.name), module)?;
                Some((export.name.clone(), ty))
            })
            .collect()
    }

    pub fn variant(&self, name: &str, module: &[String]) -> Option<&ExternalModuleExport> {
        let path = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        let export = crate::exports::resolve_export(&self.exports, module, &path)?;
        (export.kind == SymbolKind::Variant).then_some(export)
    }

    pub fn variant_path(&self, name: &str, module: &[String]) -> Option<Vec<String>> {
        Some(
            self.variant(name, module)?
                .canonical_path
                .split("::")
                .map(str::to_owned)
                .collect(),
        )
    }

    pub fn variant_value_type(&self, name: &str, module: &[String]) -> Option<Type> {
        let variant = self.variant(name, module)?;
        let owner = variant
            .module_path
            .rsplit_once("::")
            .map(|(module, _)| module)
            .unwrap_or("");
        Some(
            self.resolve(
                variant.inferred_type.as_ref()?,
                &owner
                    .split("::")
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
            ),
        )
    }

    pub(crate) fn variant_fields(
        &self,
        name: &str,
        module: &[String],
        expected: &Type,
    ) -> Option<HashMap<String, Type>> {
        let variant = self.variant(name, module)?;
        let Type::Named {
            name: owner,
            arguments,
        } = expected
        else {
            return None;
        };
        if *owner != variant.module_path {
            return None;
        }
        let parameters = self.type_parameters.get(owner)?;
        let bindings = parameters
            .parameters
            .iter()
            .map(|parameter| parameter.name.clone())
            .zip(arguments.iter().cloned())
            .collect();
        let fields = match variant.inferred_type.as_ref()? {
            Type::Function {
                parameters: Some(fields),
                ..
            } => fields
                .iter()
                .enumerate()
                .map(|(index, ty)| (index.to_string(), ty))
                .collect::<Vec<_>>(),
            _ => variant
                .fields
                .iter()
                .map(|field| (field.name.clone(), &field.ty))
                .collect(),
        };
        Some(
            fields
                .into_iter()
                .map(|(name, ty)| {
                    (
                        name,
                        self.resolve(ty, &parameters.module).substitute(&bindings),
                    )
                })
                .collect(),
        )
    }
}
