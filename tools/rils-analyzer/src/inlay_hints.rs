use super::navigation::{host_type_detail, hover_contents};
use super::*;
use rils_frontend::analysis::{InlayTypeHint, InlayTypeTarget};

impl Server {
    pub(super) fn inlay_hints(
        &self,
        params: &Value,
        builtin_documents: bool,
    ) -> Result<Value, AnyError> {
        let (_, document) = self.document(params)?;
        let Some(analysis) = self.editor_analysis(document) else {
            return Ok(json!([]));
        };
        let lines = LineIndex::new(&document.text);
        let start = params
            .pointer("/range/start")
            .map(|position| {
                lines.offset(
                    &document.text,
                    position.get("line").and_then(Value::as_u64).unwrap_or(0) as u32,
                    position
                        .get("character")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as u32,
                )
            })
            .unwrap_or(0);
        let end = params
            .pointer("/range/end")
            .map(|position| {
                lines.offset(
                    &document.text,
                    position
                        .get("line")
                        .and_then(Value::as_u64)
                        .unwrap_or(u64::MAX) as u32,
                    position
                        .get("character")
                        .and_then(Value::as_u64)
                        .unwrap_or(u64::MAX) as u32,
                )
            })
            .unwrap_or(document.text.len());
        let mut targets = HashMap::new();
        let hints = analysis
            .inlay_hints
            .iter()
            .filter(|hint| start <= hint.position && hint.position <= end)
            .map(|hint| {
                let [line, character] = lines.position(&document.text, hint.position);
                json!({
                    "position": {
                        "line": line,
                        "character": character
                    },
                    "label": self.hint_label(document, analysis, hint, builtin_documents, &mut targets),
                    "kind": 1
                })
            })
            .collect::<Vec<_>>();
        Ok(json!(hints))
    }

    fn hint_label(
        &self,
        document: &Document,
        analysis: &DocumentAnalysis,
        hint: &InlayTypeHint,
        builtin_documents: bool,
        targets: &mut HashMap<InlayTypeTarget, Option<HintInfo>>,
    ) -> Vec<Value> {
        let mut parts = Vec::new();
        let mut end = 0;
        for link in &hint.links {
            let value = &hint.label[link.range.clone()];
            let target = match &link.target {
                InlayTypeTarget::Parameter => {
                    let Some(span) = analysis
                        .visible_names(document.source_id, hint.span.start)
                        .into_iter()
                        .find(|binding| binding.name == value && binding.kind == SymbolKind::Type)
                        .and_then(|binding| binding.definition_span)
                    else {
                        continue;
                    };
                    InlayTypeTarget::Source(span)
                }
                target => target.clone(),
            };
            let Some(info) = targets
                .entry(target.clone())
                .or_insert_with(|| self.hint_info(document, &target, builtin_documents))
            else {
                continue;
            };
            if end < link.range.start {
                parts.push(json!({"value": &hint.label[end..link.range.start]}));
            }
            let mut part = json!({"value": value});
            if let Some(tooltip) = &info.tooltip {
                part["tooltip"] = tooltip.clone();
            }
            if let Some(location) = &info.location {
                part["location"] = location.clone();
            }
            parts.push(part);
            end = link.range.end;
        }
        if end < hint.label.len() {
            parts.push(json!({"value": &hint.label[end..]}));
        }
        parts
    }

    fn hint_info(
        &self,
        document: &Document,
        target: &InlayTypeTarget,
        builtin_documents: bool,
    ) -> Option<HintInfo> {
        match target {
            InlayTypeTarget::Source(span) => {
                let uri = self.document_uri_for_source(span.source)?;
                let doc = self.documents.get(uri)?;
                // Project exports may keep the last valid syntax of a dependency.
                if doc.source_id != document.source_id && doc.analysis.is_err() {
                    return None;
                }
                self.editor_analysis(doc)?.symbols.iter().find(|symbol| {
                    symbol.is_definition
                        && symbol.definition_span == Some(*span)
                        && symbol.span == *span
                        && matches!(symbol.kind, SymbolKind::Type | SymbolKind::Trait)
                        && text_at(&doc.text, *span) == symbol.name
                })?;
                Some(HintInfo {
                    // Clients use the target's ordinary hover for a source location.
                    tooltip: None,
                    location: Some(json!({"uri": uri, "range": range(&doc.text, *span)})),
                })
            }
            InlayTypeTarget::Builtin(path) => {
                let declaration = rils_builtins::builtin(path)?;
                Some(HintInfo {
                    tooltip: Some(builtin_documents::hover(declaration)),
                    location: if builtin_documents {
                        builtin_documents::location(path)
                    } else {
                        None
                    },
                })
            }
            InlayTypeTarget::Host(path) => {
                let declaration = self.host_for_source(document.source_id).host_type(path)?;
                Some(HintInfo {
                    tooltip: Some(hover_contents(
                        path.rsplit_once("::").map(|(module, _)| module.to_owned()),
                        &host_type_detail(declaration),
                        "",
                    )),
                    location: None,
                })
            }
            InlayTypeTarget::Parameter => None,
        }
    }
}

struct HintInfo {
    tooltip: Option<Value>,
    location: Option<Value>,
}
