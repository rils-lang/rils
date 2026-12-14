//! Editor queries use the same visible type paths and declarations as constructors and UFCS.
use super::*;
use crate::analysis::{SymbolKind, associated_type_detail, trait_method_detail};

impl DeclarationTypeResolver {
    fn completion_owner(&self, path: &str, module: &[String]) -> Type {
        let name = self.path(path, module, &mut HashSet::new());
        let arguments = name
            .as_ref()
            .and_then(|name| self.aliases.get(name))
            .map(|alias| {
                alias
                    .parameters
                    .iter()
                    .cloned()
                    .map(Type::Variable)
                    .collect()
            })
            .unwrap_or_default();
        self.resolve(
            &Type::Named {
                name: path.into(),
                arguments,
            },
            module,
        )
    }

    /// Preserve type parameters in field details when the constructor is still incomplete.
    pub fn constructor_field_completions(
        &self,
        path: &str,
        module: &[String],
        source: crate::SourceId,
    ) -> Option<Vec<(String, String)>> {
        if self.inaccessible_type_path(path, module).is_some() {
            return None;
        }
        if let Some(variant) = self.variant(path, module) {
            if variant.fields.is_empty() {
                return None;
            }
            let owner = path.rsplit_once("::").map_or_else(
                || Type::named(&variant.module_path),
                |(name, _)| self.completion_owner(name, module),
            );
            return Some(
                self.resolved_variant_fields(variant, &owner)?
                    .into_iter()
                    .map(|(name, ty)| {
                        let detail = crate::analysis::field_detail(&name, &ty);
                        (name, detail)
                    })
                    .collect(),
            );
        }
        let ty = self.completion_owner(path, module);
        Some(
            self.record_fields(&ty)?
                .into_iter()
                .filter_map(|(name, field_type)| {
                    let detail =
                        self.visible_field_detail(&ty, &name, &field_type, module, source)?;
                    Some((name, detail))
                })
                .collect(),
        )
    }

    pub fn visible_field_detail(
        &self,
        owner: &Type,
        name: &str,
        ty: &Type,
        module: &[String],
        source: crate::SourceId,
    ) -> Option<String> {
        let (visibility, visible) = self.field_access(owner, name, module, source)?;
        visible.then(|| crate::analysis::declared_field_detail(name, ty, Some(visibility)))
    }

    /// Directly declared trait items and enum variants, including through visible aliases.
    pub fn path_completions(
        &self,
        path: &str,
        module: &[String],
        source: crate::SourceId,
    ) -> Vec<(String, SymbolKind, String)> {
        if self.inaccessible_type_path(path, module).is_some() {
            return Vec::new();
        }
        let owner = self.completion_owner(path, module);
        if let Type::Named { name, .. } = &owner
            && let Some(contract) = self.traits.get(name).or_else(|| {
                (!self.is_declared_type(name))
                    .then(|| traits::builtin_trait_contract(name))
                    .flatten()
            })
        {
            return contract
                .methods
                .iter()
                .map(|method| {
                    (
                        method.name.clone(),
                        SymbolKind::Method,
                        trait_method_detail(method),
                    )
                })
                .chain(contract.associated_types.iter().map(|item| {
                    (
                        item.name.clone(),
                        SymbolKind::Type,
                        associated_type_detail(item),
                    )
                }))
                .collect();
        }
        if let Type::Named { name, .. } = &owner
            && self.is_declared_type(name)
        {
            // Query the defining enum's namespace. Re-export aliases only change
            // the unqualified spelling of a variant, not its name on the enum.
            let namespace = name.strip_prefix("crate::").unwrap_or(name);
            let mut items: Vec<(String, SymbolKind, String)> = self
                .exports
                .get(namespace)
                .into_iter()
                .flatten()
                .filter(|item| item.kind == SymbolKind::Variant && &item.module_path == name)
                .map(|item| {
                    (
                        item.name.clone(),
                        SymbolKind::Variant,
                        item.detail
                            .clone()
                            .unwrap_or_else(|| item.canonical_path.clone()),
                    )
                })
                .collect();
            items.extend(self.source_inherent_path_completions(&owner, module, source));
            return items;
        }
        let builtin = crate::standard_library::builtin_type_arguments(&owner)
            .map(|(decl, _)| decl)
            .or_else(|| match &owner {
                Type::Named { name, .. } => {
                    crate::standard_library::builtin_named_declaration(name)
                }
                _ => None,
            });
        builtin
            .into_iter()
            .flat_map(|decl| {
                decl.members
                    .iter()
                    .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Variant)
                    .map(|member| {
                        (
                            member.name.to_owned(),
                            SymbolKind::Variant,
                            format!("{}::{}", decl.path, member.name),
                        )
                    })
            })
            .collect()
    }
}
