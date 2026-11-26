//! Module completion consumes the same export graph as name analysis.
use super::*;

pub(super) fn add_project_completions(
    exports: &rils_frontend::exports::ExportTable,
    current: &[String],
    qualifier: &str,
    member_prefix: &str,
    module_names: &mut HashSet<String>,
    items: &mut Vec<Value>,
) {
    let path = qualifier
        .split("::")
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let Some(module) = rils_frontend::exports::resolve_module_path(exports, current, &path) else {
        return;
    };
    for export in exports.get(&module).into_iter().flatten() {
        if !export.name.starts_with(member_prefix) {
            continue;
        }
        let mut item_path = path.clone();
        item_path.push(export.name.clone());
        if rils_frontend::exports::resolve_export(exports, current, &item_path).is_none() {
            continue;
        }
        let kind = match export.kind {
            SymbolKind::Module => {
                if !module_names.insert(export.name.clone()) {
                    continue;
                }
                9
            }
            SymbolKind::Function => 3,
            SymbolKind::Trait => 8,
            SymbolKind::Type => 22,
            _ => 6,
        };
        items.push(json!({
            "label": export.name, "filterText": export.name, "insertText": export.name,
            "kind": kind, "detail": export.detail,
            "sortText": format!("1_{}", export.name),
        }));
    }
}
