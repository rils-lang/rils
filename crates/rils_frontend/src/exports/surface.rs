//! Only namespaces reached through public bindings belong to a dependency's API.
use super::{ExportTable, ExportVisibility};

pub fn public_exports(exports: &ExportTable) -> ExportTable {
    let mut result = ExportTable::new();
    let mut pending = vec![String::new()];
    while let Some(path) = pending.pop() {
        if result.contains_key(&path) {
            continue;
        }
        let Some(members) = exports.get(&path) else {
            continue;
        };
        let members = members
            .iter()
            .filter(|export| export.visibility == ExportVisibility::Public)
            .cloned()
            .collect::<Vec<_>>();
        pending.extend(
            members
                .iter()
                .filter_map(|export| export.target_module.clone()),
        );
        result.insert(path, members);
    }
    result
}
