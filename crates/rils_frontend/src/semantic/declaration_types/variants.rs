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
        if let Some(export) = crate::exports::resolve_export(&self.exports, module, &path) {
            return (export.kind == SymbolKind::Variant).then_some(export);
        }
        // A conflicting lexical binding must not silently fall back to prelude.
        if path.len() == 1
            && self.exports.get(&module.join("::")).is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| Some(&entry.name) == path.first())
            })
        {
            return None;
        }
        if let Some((owner, member)) = name.rsplit_once("::") {
            if self.inaccessible_type_path(owner, module).is_some() {
                return None;
            }
            let mut canonical = self.path(owner, module, &mut HashSet::new())?;
            if let Some(alias) = self.aliases.get(&canonical) {
                let ty = self.resolve_canonical(&Type::Named {
                    name: canonical.clone(),
                    arguments: alias
                        .parameters
                        .iter()
                        .map(|name| Type::Variable(name.clone()))
                        .collect(),
                });
                canonical = match &ty {
                    Type::Named { name, .. } => name.clone(),
                    _ => crate::standard_library::builtin_type_arguments(&ty)?
                        .0
                        .path
                        .into(),
                };
            }
            let path = crate::exports::join_path(&canonical, member);
            return self.exports.values().flatten().find(|export| {
                export.kind == SymbolKind::Variant && export.canonical_path == path
            });
        }
        let export =
            crate::exports::resolve_export(&self.exports, &[], &["prelude".into(), name.into()])?;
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

    /// Preserve fixed arguments on transparent aliases when resolving a constructor.
    pub(crate) fn variant_constructor_type(
        &self,
        name: &str,
        arguments: &[Type],
        module: &[String],
    ) -> Option<Type> {
        let variant = self.variant(name, module)?;
        Some(self.variant_owner_type(variant, name, arguments, module))
    }

    pub(crate) fn variant_owner_type(
        &self,
        variant: &ExternalModuleExport,
        name: &str,
        arguments: &[Type],
        module: &[String],
    ) -> Type {
        if let Some((owner, _)) = name.rsplit_once("::")
            && let Some(canonical) = self.path(owner, module, &mut HashSet::new())
            && self.aliases.contains_key(&canonical)
        {
            if arguments.is_empty()
                && let Some((required, _)) = self.type_parameter_range(owner, module)
            {
                return self.constructor_type(owner, &vec![Type::Unknown; required], module);
            }
            return self.constructor_type(owner, arguments, module);
        }
        self.canonical_constructor_type(
            &variant.module_path,
            arguments
                .iter()
                .map(|ty| self.resolve(ty, module))
                .collect(),
        )
    }

    pub fn variant_value_type(&self, name: &str, module: &[String]) -> Option<Type> {
        self.variant_expression_type(name, &[], module)
    }

    /// A tuple variant is a function whose parameters and result share the
    /// type arguments of the owner as spelled at this use site.
    pub(crate) fn variant_expression_type(
        &self,
        name: &str,
        arguments: &[Type],
        module: &[String],
    ) -> Option<Type> {
        let variant = self.variant(name, module)?;
        let defining_module = variant
            .module_path
            .rsplit_once("::")
            .map(|(module, _)| module)
            .unwrap_or("");
        let signature = self.resolve(
            variant.inferred_type.as_ref()?,
            &defining_module
                .split("::")
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        );
        let owner = self.variant_owner_type(variant, name, arguments, module);
        let Type::Function { return_type, .. } = &signature else {
            return Some(owner);
        };
        let mut bindings = HashMap::new();
        crate::types::infer_generic_arguments(return_type, &owner, &mut bindings).ok()?;
        // An open parameter still connects the payload and return type.
        bindings.retain(|_, ty| *ty != Type::Unknown);
        Some(signature.substitute(&bindings))
    }

    pub(crate) fn variant_fields(
        &self,
        name: &str,
        module: &[String],
        expected: &Type,
    ) -> Option<HashMap<String, Type>> {
        let variant = self.variant(name, module)?;
        Some(
            self.resolved_variant_fields(variant, expected)?
                .into_iter()
                .collect(),
        )
    }

    pub(crate) fn enum_variants(&self, ty: &Type) -> Vec<&ExternalModuleExport> {
        let owner = match ty {
            Type::Named { name, .. } => name.clone(),
            _ => match crate::standard_library::builtin_type_arguments(ty) {
                Some((owner, _)) => owner.path.to_owned(),
                None => return Vec::new(),
            },
        };
        let mut variants = self
            .exports
            .values()
            .flatten()
            .filter(|export| export.kind == SymbolKind::Variant && export.module_path == owner)
            .collect::<Vec<_>>();
        variants.sort_by(|left, right| left.canonical_path.cmp(&right.canonical_path));
        variants.dedup_by(|left, right| left.canonical_path == right.canonical_path);
        variants
    }

    /// Keep declaration order for positional patterns and diagnostic witnesses.
    pub(crate) fn resolved_variant_fields(
        &self,
        variant: &ExternalModuleExport,
        expected: &Type,
    ) -> Option<Vec<(String, Type)>> {
        let (bindings, field_module) = if let Some((owner, arguments)) =
            crate::standard_library::builtin_type_arguments(expected)
                .filter(|(owner, _)| owner.path == variant.module_path)
        {
            (
                owner
                    .type_parameters
                    .iter()
                    .map(|name| (*name).to_owned())
                    .zip(arguments.into_iter().cloned())
                    .collect(),
                Vec::new(),
            )
        } else {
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
            (
                parameters
                    .parameters
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .zip(arguments.iter().cloned())
                    .collect(),
                parameters.module.clone(),
            )
        };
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
                .map(|(name, ty)| (name, self.resolve(ty, &field_module).substitute(&bindings)))
                .collect(),
        )
    }
}
