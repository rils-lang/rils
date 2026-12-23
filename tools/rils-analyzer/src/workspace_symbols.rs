//! Workspace-wide symbol search (`workspace/symbol`).
use super::*;

#[derive(Clone, Debug)]
struct Candidate {
    rank: u8,
    name: String,
    kind: u32,
    uri: String,
    start: usize,
    end: usize,
    range: Value,
    container_name: Option<String>,
}

impl Server {
    pub(super) fn workspace_symbols(&self, params: &Value) -> Result<Value, AnyError> {
        let query = params
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let query_lower = query.to_ascii_lowercase();

        let mut candidates = Vec::new();
        for (uri, document) in &self.documents {
            let Some(analysis) = analysis(document) else {
                continue;
            };
            let fallback_module = self.document_module_path(uri);
            for symbol in &analysis.symbols {
                if !is_workspace_symbol_candidate(symbol, &document.text) {
                    continue;
                }
                let container_name = symbol_container_name(symbol, fallback_module.as_deref());
                let Some(rank) =
                    match_query_rank(&symbol.name, container_name.as_deref(), &query_lower)
                else {
                    continue;
                };
                candidates.push(Candidate {
                    rank,
                    name: symbol.name.clone(),
                    kind: workspace_symbol_kind(symbol),
                    uri: uri.clone(),
                    start: symbol.span.start,
                    end: symbol.span.end,
                    range: range(&document.text, symbol.span),
                    container_name,
                });
            }
        }

        candidates.sort_by(|left, right| {
            left.rank
                .cmp(&right.rank)
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.uri.cmp(&right.uri))
                .then_with(|| left.start.cmp(&right.start))
                .then_with(|| left.end.cmp(&right.end))
        });
        candidates.dedup_by(|left, right| {
            left.uri == right.uri
                && left.start == right.start
                && left.end == right.end
                && left.name == right.name
        });

        let results = candidates
            .into_iter()
            .map(|item| {
                let mut entry = json!({
                    "name": item.name,
                    "kind": item.kind,
                    "location": {
                        "uri": item.uri,
                        "range": item.range,
                    }
                });
                if let Some(container) = item.container_name
                    && !container.is_empty()
                {
                    entry["containerName"] = Value::String(container);
                }
                entry
            })
            .collect::<Vec<_>>();
        Ok(json!(results))
    }

    fn document_module_path(&self, uri: &str) -> Option<String> {
        let document = self.documents.get(uri)?;
        let project = self.project_for_source(document.source_id)?;
        let index = self.project_semantics(project)?;
        let module = index.module(document.source_id)?;
        Some(module.path.clone())
    }
}

fn is_workspace_symbol_candidate(symbol: &SymbolOccurrence, text: &str) -> bool {
    if !symbol.is_definition {
        return false;
    }
    if symbol.definition_span.is_some_and(|def| def != symbol.span) {
        // Skip `use` import re-bindings whose actual declaration lives elsewhere.
        return false;
    }
    if let (Some(sym_id), Some(def_id)) = (symbol.symbol_id, symbol.definition_id)
        && sym_id != def_id
    {
        return false;
    }
    if text.get(symbol.span.start..symbol.span.end) != Some(symbol.name.as_str()) {
        return false;
    }
    match symbol.kind {
        SymbolKind::Parameter => false,
        SymbolKind::Variable => symbol
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("const ") || detail.contains("static ")),
        SymbolKind::Type => {
            // Skip generic type parameter declarations (`T`, `K`, `V`), which carry neither a
            // module/type container nor a declaration detail string.
            symbol.container.is_some() || symbol.detail.is_some()
        }
        SymbolKind::Function
        | SymbolKind::Macro
        | SymbolKind::Trait
        | SymbolKind::Method
        | SymbolKind::Field
        | SymbolKind::Variant
        | SymbolKind::Module => true,
    }
}

fn workspace_symbol_kind(symbol: &SymbolOccurrence) -> u32 {
    if symbol.kind == SymbolKind::Variable
        && symbol
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("const "))
    {
        // LSP SymbolKind::Constant = 14
        return 14;
    }
    if symbol.kind == SymbolKind::Type
        && symbol
            .detail
            .as_deref()
            .is_some_and(|detail| detail.starts_with("enum "))
    {
        // LSP SymbolKind::Enum = 10
        return 10;
    }
    document_symbol_kind(symbol.kind)
}

fn symbol_container_name(
    symbol: &SymbolOccurrence,
    fallback_module: Option<&str>,
) -> Option<String> {
    match &symbol.container {
        Some(SymbolContainer::Type(name)) if !name.is_empty() => Some(name.clone()),
        Some(SymbolContainer::Module(name)) if !name.is_empty() => Some(name.clone()),
        _ => fallback_module.filter(|m| !m.is_empty()).map(str::to_owned),
    }
}

fn match_query_rank(name: &str, container: Option<&str>, query_lower: &str) -> Option<u8> {
    if query_lower.is_empty() {
        return Some(0);
    }
    let name_lower = name.to_ascii_lowercase();
    if name_lower == query_lower {
        return Some(0);
    }
    if name_lower.starts_with(query_lower) {
        return Some(1);
    }
    if name_lower.contains(query_lower) {
        return Some(2);
    }
    if let Some(container) = container {
        let qualified = format!("{}::{}", container.to_ascii_lowercase(), name_lower);
        if qualified.contains(query_lower) {
            return Some(2);
        }
    }
    if is_subsequence(query_lower, &name_lower) {
        return Some(3);
    }
    None
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut hay = haystack.chars();
    for ch in needle.chars() {
        if !hay.any(|candidate| candidate == ch) {
            return false;
        }
    }
    true
}
