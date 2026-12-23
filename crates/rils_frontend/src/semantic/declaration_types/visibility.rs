use super::*;
use crate::ast::Visibility;

#[derive(Clone, Debug)]
pub(super) struct StructFields {
    pub name: std::sync::Arc<str>,
    pub declaration: crate::Span,
    pub members: HashMap<String, DeclaredField>,
}

#[derive(Clone, Debug)]
pub(super) struct DeclaredField {
    pub index: usize,
    pub span: crate::Span,
    pub visibility: Visibility,
    pub scope: crate::exports::ExportVisibility,
}

impl DeclarationTypeResolver {
    pub(crate) fn validate_visibility(
        &self,
        visibility: &Visibility,
        module: &[String],
        source: crate::SourceId,
    ) -> Result<(), &'static str> {
        self.packages.scope(visibility, module, source).map(|_| ())
    }

    pub fn module_exports(&self) -> &crate::exports::ExportTable {
        &self.exports
    }

    pub fn scoped_module_members<'a>(
        &'a self,
        owner: &[String],
        caller: &'a [String],
    ) -> impl Iterator<Item = &'a str> {
        self.exports
            .get(&owner.join("::"))
            .into_iter()
            .flatten()
            .filter(move |entry| {
                matches!(
                    entry.visibility,
                    crate::exports::ExportVisibility::Scoped { explicit: true, .. }
                ) && entry.visibility.visible_from(caller)
            })
            .map(|entry| entry.name.as_str())
    }

    /// The declaration and accessibility of a named field on a resolved receiver.
    pub fn field_access(
        &self,
        ty: &Type,
        field: &str,
        module: &[String],
        source: crate::SourceId,
    ) -> Option<(Visibility, bool)> {
        let ty = self.peel_deref_for_field(ty, field);
        let Type::Named { name, .. } = &ty else {
            return None;
        };
        let Some(owner) = self.fields.get(name) else {
            if !self.is_declared_type(name)
                && crate::standard_library::builtin_member_for_type(&ty, field)
                    .is_some_and(|member| member.kind == rils_builtins::BuiltinMemberKind::Field)
            {
                return Some((Visibility::Public, true));
            }
            // Only the public fields of an imported package's declaration are accessible.
            let (namespace, _) = name.rsplit_once("::").unwrap_or(("", name));
            let export = self.exports.get(namespace)?.iter().find(|item| {
                item.canonical_path == *name && item.kind == crate::analysis::SymbolKind::Type
            })?;
            let visibility = export
                .fields
                .iter()
                .find(|member| member.name == field)?
                .visibility
                .as_ref()?;
            return Some((visibility.clone(), visibility.is_public()));
        };
        let field = owner.members.get(field)?;
        let visible = field.visibility.is_public()
            || (self.packages.sources.get(&source)
                == self.packages.sources.get(&owner.declaration.source)
                && field.scope.contains_module(module));
        Some((field.visibility.clone(), visible))
    }

    pub(super) fn is_inherent_method_visible(
        &self,
        method: &method_signature::InherentMethod,
        module: &[String],
        source: crate::SourceId,
    ) -> bool {
        method.visibility.is_public()
            || (self.packages.sources.get(&source)
                == self.packages.sources.get(&method.definition.source)
                && method.scope.contains_module(module))
    }

    /// Accessibility of an inherent instance method on a resolved receiver (following deref chain).
    pub fn inherent_method_access(
        &self,
        ty: &Type,
        name: &str,
        module: &[String],
        source: crate::SourceId,
    ) -> Option<(Visibility, bool)> {
        let mut current = match ty {
            Type::Reference { inner, .. } => inner.as_ref().clone(),
            other => other.clone(),
        };
        let mut visited = HashSet::new();
        for _ in 0..32 {
            if !visited.insert(current.to_string()) {
                break;
            }
            let mut matches = self
                .inherent_methods
                .iter()
                .filter_map(|decl| decl.matching_method(self, &current, name).map(|(m, _)| m));
            if let Some(method) = matches.next() {
                if matches.next().is_some() {
                    return None;
                }
                let visible = self.is_inherent_method_visible(method, module, source);
                return Some((method.visibility.clone(), visible));
            }
            let Some(next) = self.deref_step(&current) else {
                break;
            };
            current = next;
        }
        None
    }

    /// Accessibility of an inherent associated function or method accessed via `Type::member`.
    pub fn inherent_associated_method_access(
        &self,
        owner: &Type,
        member: &str,
        module: &[String],
        source: crate::SourceId,
    ) -> Option<(Visibility, bool)> {
        let mut resolved = self.associated_owner(owner, module);
        let Type::Named {
            name: canonical_owner,
            arguments,
        } = &mut resolved
        else {
            return None;
        };
        if self.traits.contains_key(canonical_owner.as_str())
            || !self.is_declared_type(canonical_owner)
        {
            return None;
        }
        let canonical_owner = canonical_owner.clone();
        if arguments.is_empty()
            && let Some(declaration) = self.type_parameters.get(&canonical_owner)
        {
            arguments.extend(
                declaration
                    .parameters
                    .iter()
                    .map(|p| Type::Variable(format!("#owner:{canonical_owner}:{}", p.name))),
            );
        }
        let mut matches = self.inherent_methods.iter().filter_map(|decl| {
            decl.matching_method(self, &resolved, member)
                .map(|(m, _)| m)
        });
        if let Some(method) = matches.next() {
            if matches.next().is_some() {
                return None;
            }
            let visible = self.is_inherent_method_visible(method, module, source);
            return Some((method.visibility.clone(), visible));
        }
        let mut by_owner = self.inherent_methods.iter().filter_map(|decl| {
            let method = decl.methods.get(member)?;
            let Type::Named { name, .. } = self.resolve(&decl.target, &decl.module) else {
                return None;
            };
            (name == canonical_owner).then_some(method)
        });
        let method = by_owner.next()?;
        if by_owner.next().is_some() {
            return None;
        }
        let visible = self.is_inherent_method_visible(method, module, source);
        Some((method.visibility.clone(), visible))
    }

    pub fn inaccessible_type(&self, ty: &Type, module: &[String]) -> Option<String> {
        let child = |ty: &Type| self.inaccessible_type(ty, module);
        let children = |types: &[Type]| types.iter().find_map(child);
        match ty {
            Type::Named { name, arguments } => self
                .inaccessible_type_path(name, module)
                .or_else(|| children(arguments)),
            Type::ConstrainedTrait {
                name,
                arguments,
                bindings,
            } => self
                .inaccessible_type_path(name, module)
                .or_else(|| children(arguments))
                .or_else(|| bindings.iter().find_map(|(_, ty)| child(ty))),
            Type::Tuple(types) => children(types),
            Type::Option(ty)
            | Type::Slice(ty)
            | Type::Array { element: ty, .. }
            | Type::ArrayParameter { element: ty, .. }
            | Type::Reference { inner: ty, .. } => child(ty),
            Type::Result(ok, error) => child(ok).or_else(|| child(error)),
            Type::Function {
                parameters,
                return_type,
            } => parameters
                .as_ref()
                .and_then(|types| children(types))
                .or_else(|| child(return_type)),
            Type::BoundVariable { bounds, .. } => children(bounds),
            Type::Associated {
                base,
                trait_arguments,
                arguments,
                ..
            } => child(base)
                .or_else(|| children(trait_arguments))
                .or_else(|| children(arguments)),
            _ => None,
        }
    }

    fn is_visible_prelude_type_or_trait(&self, module: &[String], segments: &[String]) -> bool {
        if segments.len() != 1 || !self.packages.is_root_package(module) {
            return false;
        }
        let owner = module.join("::");
        let name = &segments[0];
        if self
            .exports
            .get(&owner)
            .is_some_and(|entries| entries.iter().any(|entry| entry.name == *name))
            || self
                .imports
                .get(&owner)
                .is_some_and(|entries| entries.iter().any(|(binding, _, _)| binding == name))
        {
            return false;
        }
        self.exports.get("").is_some_and(|entries| {
            entries.iter().any(|export| {
                export.name == *name
                    && export.is_prelude
                    && matches!(
                        export.kind,
                        crate::analysis::SymbolKind::Type | crate::analysis::SymbolKind::Trait
                    )
            })
        })
    }

    fn is_visible_type_or_trait_export(&self, module: &[String], segments: &[String]) -> bool {
        if let Some(export) = self.resolve_export(module, segments) {
            return matches!(
                export.kind,
                crate::analysis::SymbolKind::Type | crate::analysis::SymbolKind::Trait
            );
        }
        self.is_visible_prelude_type_or_trait(module, segments)
    }

    /// Rejects private type paths used outside their declaring module tree.
    /// This checks source paths before transparent aliases are expanded.
    pub fn inaccessible_type_path(&self, name: &str, module: &[String]) -> Option<String> {
        let segments = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        if self.resolve_export(module, &segments).is_some()
            || self.is_visible_prelude_type_or_trait(module, &segments)
        {
            return None;
        }
        if segments.len() >= 2
            && self.is_visible_type_or_trait_export(module, &segments[..segments.len() - 1])
        {
            return None;
        }
        let path = self.path(name, module, &mut HashSet::new()).or_else(|| {
            let (owner, _) = name.rsplit_once("::")?;
            self.path(owner, module, &mut HashSet::new())
        })?;
        if name.contains("::")
            && let Some(binding) = self.inaccessible_source_binding(name, module).or_else(|| {
                let (owner, _) = name.rsplit_once("::")?;
                self.inaccessible_source_binding(owner, module)
            })
        {
            return Some(binding);
        }
        let mut prefix = path.as_str();
        loop {
            if let Some(owner) = self.private_paths.get(prefix)
                && !owner.visible_from(module)
            {
                return Some(prefix.to_owned());
            }
            match prefix.rsplit_once("::") {
                Some((parent, _)) => prefix = parent,
                None => return None,
            }
        }
    }
}
