//! Native type exports retain the identity and module paths of their declarations.
use super::{ExportTable, ExportVisibility, external::ensure_module, join_path};
use crate::{
    Type,
    analysis::{ExternalModuleExport, SymbolKind},
};
use rils_builtins::BuiltinKind;
use std::collections::HashSet;

pub(crate) fn extend_builtin_types(exports: &mut ExportTable, host_types: &HashSet<String>) {
    // The prelude may refer to the declaring enum directly (Option::Some).
    for declaration in rils_builtins::BUILTINS
        .iter()
        .filter(|item| item.kind == BuiltinKind::Enum)
    {
        if !exports.contains_key(declaration.path) {
            super::variants::extend_enum_variants(exports, declaration.path, declaration.path);
        }
    }
    let mut pending = rils_builtins::BUILTIN_MODULES
        .iter()
        .map(|module| module.path.to_owned())
        .collect::<Vec<_>>();
    let mut visited = HashSet::new();
    while let Some(module) = pending.pop() {
        if !visited.insert(module.clone()) {
            continue;
        }
        for name in rils_builtins::builtin_module_members(&module) {
            let path = join_path(&module, name);
            if let Some(export) = super::variants::builtin_variant_export(&path, name) {
                let members = exports.entry(module.clone()).or_default();
                if !members.iter().any(|entry| entry.name == *name) {
                    members.push(export);
                }
                continue;
            }
            if !rils_builtins::builtin_module_members(&path).is_empty() {
                pending.push(path.clone());
            }
            let Some(declaration) = crate::standard_library::builtin_named_declaration(&path)
            else {
                continue;
            };
            let (kind, label) = match declaration.kind {
                BuiltinKind::Primitive => (SymbolKind::Type, "type"),
                BuiltinKind::Struct => (SymbolKind::Type, "struct"),
                BuiltinKind::Enum => (SymbolKind::Type, "enum"),
                BuiltinKind::Trait => (SymbolKind::Trait, "trait"),
                _ => continue,
            };
            ensure_module(exports, &module, host_types);
            if declaration.kind == BuiltinKind::Enum {
                super::variants::extend_enum_variants(exports, &path, declaration.path);
            }
            let members = exports.entry(module.clone()).or_default();
            if members.iter().any(|export| export.name == *name) {
                continue;
            }
            let arguments = declaration
                .type_parameters
                .iter()
                .map(|name| Type::Variable((*name).into()))
                .collect::<Vec<_>>();
            let ty = Type::from_builtin_name(declaration.path, &arguments).unwrap_or_else(|| {
                Type::Named {
                    name: declaration.path.into(),
                    arguments,
                }
            });
            members.push(ExternalModuleExport {
                canonical_path: declaration.path.into(),
                visibility: ExportVisibility::Public,
                declaration_visibility: ExportVisibility::Public,
                name: (*name).into(),
                target_module: (declaration.kind == BuiltinKind::Enum).then_some(path),
                span: None,
                definition_id: None,
                external_function: None,
                kind,
                detail: Some(format!("{label} {ty}\n\n{}", declaration.documentation)),
                inferred_type: Some(ty),
                module_path: module.clone(),
                fields: Vec::new(),
                is_prelude: false,
            });
        }
    }
}
