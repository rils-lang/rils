use super::*;

impl Server {
    pub(super) fn document_symbols(&self, params: &Value) -> Result<Value, AnyError> {
        let (_, document) = self.document(params)?;
        let Some(analysis) = analysis(document) else {
            return Ok(json!([]));
        };
        let lines = LineIndex::new(&document.text);
        let symbols = analysis
            .symbols
            .iter()
            .filter(|symbol| symbol.is_definition)
            .map(|symbol| {
                let symbol_range = lines.range(&document.text, symbol.span);
                json!({
                    "name": symbol.name,
                    "kind": document_symbol_kind(symbol.kind),
                    "range": symbol_range.clone(),
                    "selectionRange": symbol_range
                })
            })
            .collect::<Vec<_>>();
        Ok(json!(symbols))
    }

    pub(super) fn semantic_tokens(&self, params: &Value) -> Result<Value, AnyError> {
        let (_, document) = self.document(params)?;
        let Some(analysis) = self.editor_analysis(document) else {
            return Ok(json!({ "data": [] }));
        };
        let mut symbols = analysis.symbols.iter().collect::<Vec<_>>();
        symbols.sort_by_key(|symbol| (symbol.span.start, symbol.span.end, !symbol.is_definition));

        let lines = LineIndex::new(&document.text);
        let mut previous_line = 0_u32;
        let mut previous_character = 0_u32;
        let mut previous_span: Option<(usize, usize)> = None;
        let mut data = Vec::with_capacity(symbols.len() * 5);
        for symbol in symbols {
            if previous_span.is_some_and(|(_, prev_end)| symbol.span.start < prev_end) {
                continue;
            }
            let start = lines.position(&document.text, symbol.span.start);
            let end = lines.position(&document.text, symbol.span.end);
            if start[0] != end[0] || end[1] <= start[1] {
                continue;
            }
            let delta_line = start[0] - previous_line;
            let delta_start = if delta_line == 0 {
                start[1] - previous_character
            } else {
                start[1]
            };
            data.extend([
                delta_line,
                delta_start,
                end[1] - start[1],
                if matches!(symbol.name.as_str(), "self" | "crate" | "super") {
                    11
                } else {
                    semantic_token_kind(symbol.kind)
                },
                u32::from(symbol.is_definition),
            ]);
            previous_line = start[0];
            previous_character = start[1];
            previous_span = Some((symbol.span.start, symbol.span.end));
        }
        Ok(json!({ "data": data }))
    }
}
