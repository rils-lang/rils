use super::{DeclarationTypeResolver, visibility::StructFields};
use crate::{
    Type,
    analysis::{ExternalModuleExport, ExternalTypeField},
    ast::{EnumVariant, NamedField},
    semantic::{NominalOwner, VariantId},
    standard_library,
};

pub(in crate::semantic) struct PatternFields<'a> {
    pub owner: NominalOwner,
    pub variant: Option<usize>,
    fields: Fields<'a>,
}

enum Fields<'a> {
    Struct(&'a StructFields),
    Export(&'a [ExternalTypeField]),
    Builtin(&'static [NamedField]),
}

impl PatternFields<'_> {
    pub fn len(&self) -> usize {
        match self.fields {
            Fields::Struct(s) => s.members.len(),
            Fields::Export(fields) => fields.len(),
            Fields::Builtin(fields) => fields.len(),
        }
    }

    pub fn field_index(&self, name: &str) -> Option<usize> {
        match self.fields {
            Fields::Struct(s) => s.members.get(name).map(|f| f.index),
            Fields::Export(fields) => fields.iter().position(|f| f.name == name),
            Fields::Builtin(fields) => fields.iter().position(|f| f.name == name),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::semantic) enum VariantShape {
    Unit,
    Tuple(usize),
    Record,
}

impl VariantShape {
    pub(super) fn of(variant: &EnumVariant) -> Self {
        match variant {
            EnumVariant::Unit { .. } => Self::Unit,
            EnumVariant::Tuple { fields, .. } => Self::Tuple(fields.len()),
            EnumVariant::Record { .. } => Self::Record,
        }
    }
}

impl DeclarationTypeResolver {
    fn builtin_pattern_variant(
        &self,
        export: Option<&ExternalModuleExport>,
        path: &str,
        module: &[String],
    ) -> Option<(
        &'static standard_library::BuiltinEnumDeclaration,
        usize,
        &'static EnumVariant,
    )> {
        let canonical = export.map_or(path, |e| e.canonical_path.as_str());
        let (owner, member) = canonical.rsplit_once("::")?;
        // An exported path is already canonical. Resolving it a second time in
        // the current module could capture a local type with the same spelling.
        let decl = if export.is_some() {
            standard_library::BuiltinEnumDeclaration::named(owner)?
        } else {
            let ty = self.constructor_type(owner, &[], module);
            match &ty {
                Type::Named { name, .. } if !self.is_declared_type(name) => {
                    standard_library::BuiltinEnumDeclaration::named(name)?
                }
                _ => standard_library::BuiltinEnumDeclaration::named(
                    standard_library::builtin_type_arguments(&ty)?.0.path,
                )?,
            }
        };
        let (index, variant) = decl
            .variants
            .iter()
            .enumerate()
            .find(|(_, v)| v.name() == member)?;
        Some((decl, index, variant))
    }

    pub(in crate::semantic) fn positional_variant(
        &self,
        path: &str,
        module: &[String],
        host: Option<&rils_host::HostContract>,
    ) -> Option<(VariantId<NominalOwner>, VariantShape)> {
        let export = self.variant(path, module);
        let canonical = export.map_or(path, |e| e.canonical_path.as_str());
        if let Some(variant) = self.source_variants.get(canonical) {
            return Some(variant.clone());
        }
        if let Some((decl, index, variant)) = self.builtin_pattern_variant(export, path, module) {
            return Some((
                VariantId {
                    owner: NominalOwner::Builtin(decl.name),
                    index,
                    native: decl.native_branch(index),
                },
                VariantShape::of(variant),
            ));
        }
        let (owner, member) = canonical.rsplit_once("::")?;
        let Type::Named { name, .. } = self.resolve(&Type::named(owner), module) else {
            return None;
        };
        let decl = host?.host_type(&name)?.enum_definition.as_ref()?;
        let index = decl.variant_index(member)?;
        Some((
            VariantId {
                owner: NominalOwner::Host(name.into()),
                index,
                native: None,
            },
            VariantShape::Unit,
        ))
    }

    pub(in crate::semantic) fn pattern_fields(
        &self,
        path: &str,
        module: &[String],
    ) -> Option<PatternFields<'_>> {
        let export = self.variant(path, module);
        if let Some(export) = export
            && let Some((id, VariantShape::Record)) =
                self.source_variants.get(&export.canonical_path)
        {
            return Some(PatternFields {
                owner: id.owner.clone(),
                variant: Some(id.index),
                fields: Fields::Export(&export.fields),
            });
        }
        if let Some((decl, index, EnumVariant::Record { fields, .. })) =
            self.builtin_pattern_variant(export, path, module)
        {
            return Some(PatternFields {
                owner: NominalOwner::Builtin(decl.name),
                variant: Some(index),
                fields: Fields::Builtin(fields),
            });
        }
        let Type::Named { name, .. } = self.constructor_type(path, &[], module) else {
            return None;
        };
        if let Some(decl) = self.fields.get(&name) {
            return Some(PatternFields {
                owner: NominalOwner::Source {
                    name: decl.name.clone(),
                    declaration: decl.declaration,
                },
                variant: None,
                fields: Fields::Struct(decl),
            });
        }
        let decl = standard_library::builtin_struct_declarations()
            .iter()
            .find(|decl| decl.name == name && !decl.opaque_native)?;
        Some(PatternFields {
            owner: NominalOwner::Builtin(decl.name),
            variant: None,
            fields: Fields::Builtin(&decl.fields),
        })
    }
}
