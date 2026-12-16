//! Native variants use the same export graph as source enum declarations.
use super::*;

pub(super) fn builtin_variant_export(path: &str, name: &str) -> Option<ExternalModuleExport> {
    let (owner, member) = rils_builtins::builtin_variant(path)?;
    Some(ExternalModuleExport {
        canonical_path: join_path(owner.path, member.name),
        visibility: ExportVisibility::Public,
        declaration_visibility: ExportVisibility::Public,
        name: name.into(),
        target_module: None,
        span: None,
        definition_id: None,
        external_function: None,
        kind: SymbolKind::Variant,
        inferred_type: crate::standard_library::standard_variant_type(path),
        detail: Some(member.documentation.into()),
        module_path: owner.path.into(),
        fields: Vec::new(),
        is_prelude: false,
    })
}

pub(super) fn extend_enum_variants(exports: &mut ExportTable, path: &str, owner: &str) {
    let Some(declaration) = crate::standard_library::builtin_named_declaration(owner) else {
        return;
    };
    let members = exports.entry(path.into()).or_default();
    for member in declaration.members {
        if member.kind == rils_builtins::BuiltinMemberKind::Variant
            && !members.iter().any(|entry| entry.name == member.name)
            && let Some(export) =
                builtin_variant_export(&join_path(owner, member.name), member.name)
        {
            members.push(export);
        }
    }
}
