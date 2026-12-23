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
    ) -> Option<Vec<(String, String, Option<crate::Span>)>> {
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
                        let span = variant
                            .fields
                            .iter()
                            .find(|member| member.name == name)
                            .map(|member| member.span);
                        let detail = crate::analysis::field_detail(&name, &ty);
                        (name, detail, span)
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
                    let span = self.field_definition_span(&ty, &name);
                    Some((name, detail, span))
                })
                .collect(),
        )
    }

    pub fn field_definition_span(&self, ty: &Type, field: &str) -> Option<crate::Span> {
        let ty = self.peel_deref_for_field(ty, field);
        let Type::Named { name, .. } = &ty else {
            return None;
        };
        if let Some(owner) = self.fields.get(name) {
            return owner.members.get(field).map(|member| member.span);
        }
        let (namespace, _) = name.rsplit_once("::").unwrap_or(("", name));
        let export = self.exports.get(namespace)?.iter().find(|item| {
            item.canonical_path == *name && item.kind == crate::analysis::SymbolKind::Type
        })?;
        export
            .fields
            .iter()
            .find(|member| member.name == field)
            .map(|member| member.span)
    }

    pub fn inherent_method_span(&self, receiver: &Type, name: &str) -> Option<crate::Span> {
        let (resolved, _) = self.resolve_member_target(receiver, name);
        self.source_method_span(&resolved, name)
            .or_else(|| self.source_method_span(receiver, name))
    }

    pub fn trait_member_span(&self, required: &Type, member: &str) -> Option<crate::Span> {
        self.trait_member_symbol(required, member)
            .and_then(|(_, span)| span)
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
    ) -> Vec<(String, SymbolKind, String, Option<crate::Span>)> {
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
            let is_source = self.traits.contains_key(name);
            return contract
                .methods
                .iter()
                .map(|method| {
                    (
                        method.name.clone(),
                        SymbolKind::Method,
                        trait_method_detail(method),
                        is_source.then_some(method.name_span),
                    )
                })
                .chain(contract.associated_types.iter().map(|item| {
                    (
                        item.name.clone(),
                        SymbolKind::Type,
                        associated_type_detail(item),
                        is_source.then_some(item.name_span),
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
            let mut items: Vec<(String, SymbolKind, String, Option<crate::Span>)> = self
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
                        item.span,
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
                            None,
                        )
                    })
            })
            .collect()
    }
}
