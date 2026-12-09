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

    /// Rejects private type paths used outside their declaring module tree.
    /// This checks source paths before transparent aliases are expanded.
    pub fn inaccessible_type_path(&self, name: &str, module: &[String]) -> Option<String> {
        let segments = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        if crate::exports::resolve_export(&self.exports, module, &segments).is_some() {
            return None;
        }
        let path = self.path(name, module, &mut HashSet::new()).or_else(|| {
            let (owner, _) = name.rsplit_once("::")?;
            self.path(owner, module, &mut HashSet::new())
        })?;
        if name.contains("::")
            && let Some(binding) = self.inaccessible_source_binding(name, module)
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
