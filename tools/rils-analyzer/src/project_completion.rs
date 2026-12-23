//! Module completion consumes the same export graph as name analysis.
use super::*;

pub(super) struct ProjectCompletionQuery<'a> {
    pub(super) current_source: SourceId,
    pub(super) exports: &'a rils_frontend::exports::ExportTable,
    pub(super) declarations: Option<&'a DeclarationTypeResolver>,
    pub(super) current: &'a [String],
    pub(super) qualifier: &'a str,
    pub(super) member_prefix: &'a str,
}

pub(super) fn add_project_completions(
    server: &Server,
    query: &ProjectCompletionQuery<'_>,
    module_names: &mut HashSet<String>,
    items: &mut Vec<Value>,
) {
    let ProjectCompletionQuery {
        current_source,
        exports,
        declarations,
        current,
        qualifier,
        member_prefix,
    } = *query;
    let path = qualifier
        .split("::")
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let module = match declarations {
        Some(decls) => decls.resolve_module_path_in(exports, current, &path),
        None => rils_frontend::exports::resolve_module_path(exports, current, &path),
    };
    let Some(module) = module else {
        return;
    };
    for export in exports.get(&module).into_iter().flatten() {
        if !export.name.starts_with(member_prefix) {
            continue;
        }
        let mut item_path = path.clone();
        item_path.push(export.name.clone());
        let visible = match declarations {
            Some(decls) => decls
                .resolve_export_in(exports, current, &item_path)
                .is_some(),
            None => rils_frontend::exports::resolve_export(exports, current, &item_path).is_some(),
        };
        if !visible {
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
        let mut item = json!({
            "label": export.name, "filterText": export.name, "insertText": export.name,
            "kind": kind, "detail": export.detail,
            "sortText": format!("1_{}", export.name),
        });
        if let Some(doc) = server.export_doc(current_source, export) {
            item["documentation"] = doc_comments::markdown_doc(&doc);
        }
        items.push(item);
    }
}
