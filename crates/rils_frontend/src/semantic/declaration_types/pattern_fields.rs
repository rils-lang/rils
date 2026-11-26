use super::{DeclarationTypeResolver, visibility::StructFields};
use crate::{
    Type,
    analysis::ExternalTypeField,
    ast::{EnumVariant, NamedField},
    semantic::RecordOwner,
    standard_library,
};

pub(in crate::semantic) struct PatternFields<'a> {
    pub owner: RecordOwner,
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

impl DeclarationTypeResolver {
    pub(in crate::semantic) fn builtin_pattern_variant(
        &self,
        path: &str,
        module: &[String],
    ) -> Option<(&'static str, usize, &'static EnumVariant)> {
        let (owner, member) = path.rsplit_once("::")?;
        let Type::Named { name, .. } = self.constructor_type(owner, &[], module) else {
            return None;
        };
        if self.is_declared_type(&name) {
            return None;
        }
        let decl = standard_library::builtin_enum_declarations()
            .iter()
            .find(|decl| decl.name == name)?;
        let (index, variant) =
            decl.variants
                .iter()
                .enumerate()
                .find(|(_, variant)| match variant {
                    EnumVariant::Unit { name, .. }
                    | EnumVariant::Tuple { name, .. }
                    | EnumVariant::Record { name, .. } => name == member,
                })?;
        Some((decl.name, index, variant))
    }

    pub(in crate::semantic) fn pattern_fields(
        &self,
        path: &str,
        module: &[String],
    ) -> Option<PatternFields<'_>> {
        let export = self.variant(path, module);
        if let Some(export) = export
            && let Some((owner, index)) = self.record_variants.get(&export.canonical_path)
        {
            return Some(PatternFields {
                owner: owner.clone(),
                variant: Some(*index),
                fields: Fields::Export(&export.fields),
            });
        }
        let canonical = export.map_or(path, |e| e.canonical_path.as_str());
        if let Some((owner, index, EnumVariant::Record { fields, .. })) =
            self.builtin_pattern_variant(canonical, module)
        {
            return Some(PatternFields {
                owner: RecordOwner::Builtin(owner),
                variant: Some(index),
                fields: Fields::Builtin(fields),
            });
        }
        let Type::Named { name, .. } = self.constructor_type(path, &[], module) else {
            return None;
        };
        if let Some(decl) = self.fields.get(&name) {
            return Some(PatternFields {
                owner: RecordOwner::Source {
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
            owner: RecordOwner::Builtin(decl.name),
            variant: None,
            fields: Fields::Builtin(&decl.fields),
        })
    }
}
