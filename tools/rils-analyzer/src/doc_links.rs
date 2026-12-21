//! Rustdoc intra-doc link resolution and Markdown rewriting (`[`Item`]`, `[text](`Item`)`, `[text][`Item`]`).
use super::*;

impl Server {
    /// Rewrite Rustdoc intra-doc links inside `markdown` relative to `doc_source`.
    ///
    /// Resolvable workspace/dependency targets become clickable `file:///...#L<line>`
    /// Markdown links; unresolvable targets degrade cleanly to inline code or plain
    /// label text so raw shortcut brackets `[` `]` never leak into VS Code hover UI.
    pub(super) fn render_doc_markdown(&self, doc_source: SourceId, markdown: String) -> String {
        rewrite_intra_doc_links(&markdown, |target| {
            self.resolve_intra_doc_link(doc_source, target)
        })
    }

    fn source_uri(&self, source: SourceId) -> Option<&str> {
        if source == SourceId::UNKNOWN || source.is_generated() {
            return None;
        }
        let uri = self.document_uri_for_source(source).or_else(|| {
            self.compilation
                .sources()
                .source_file(source)
                .map(|file| file.name.as_str())
        })?;
        uri.starts_with("file://").then_some(uri)
    }

    fn resolve_intra_doc_link(&self, doc_source: SourceId, raw_target: &str) -> Option<String> {
        if doc_source == SourceId::UNKNOWN || doc_source.is_generated() {
            return None;
        }
        let segments = parse_doc_link_segments(raw_target)?;
        let resolved = self.resolve_intra_doc_target(doc_source, &segments)?;
        match resolved {
            ResolvedLinkTarget::Span(span) => {
                let uri = self.source_uri(span.source)?;
                let line = self
                    .source_text(span.source)
                    .map(|text| line_number_1based(text, span.start))
                    .unwrap_or(1);
                Some(format!("{uri}#L{line}"))
            }
            ResolvedLinkTarget::Source(source) => {
                let uri = self.source_uri(source)?;
                Some(format!("{uri}#L1"))
            }
        }
    }

    fn resolve_intra_doc_target(
        &self,
        doc_source: SourceId,
        segments: &[String],
    ) -> Option<ResolvedLinkTarget> {
        let project_context = self.loaded_project_for_source(doc_source);
        if let Some((snapshot, index)) = project_context {
            let file_module: Vec<String> = index
                .module(doc_source)
                .map(|module| {
                    module
                        .path
                        .split("::")
                        .filter(|part| !part.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let decls = snapshot.declarations();
            if let Some(target) =
                resolve_in_declarations(decls, Some(index), &file_module, segments, doc_source)
            {
                return Some(target);
            }
            // Fall back to the declaring package root (for example, `App::parse` referenced
            // from `cli::parser` where `App` is re-exported at `cli`).
            if file_module.len() > 1 {
                let pkg_root: &[String] = if index
                    .module_graph()
                    .is_dependency_package(file_module[0].as_str())
                {
                    &file_module[..1]
                } else {
                    &[]
                };
                if let Some(target) =
                    resolve_in_declarations(decls, Some(index), pkg_root, segments, doc_source)
                {
                    return Some(target);
                }
            }
            if segments.len() == 1
                && let Some(analysis) = snapshot.document(doc_source)
                && let Some(span) = find_same_file_definition(analysis, doc_source, &segments[0])
            {
                return Some(ResolvedLinkTarget::Span(span));
            }
        }
        if let Some(document) = self
            .documents
            .values()
            .find(|doc| doc.source_id == doc_source)
        {
            if let Some(decls) = self.completion_declarations(document) {
                let file_module = self.document_module(doc_source);
                if let Some(target) =
                    resolve_in_declarations(decls, None, &file_module, segments, doc_source)
                {
                    return Some(target);
                }
            }
            if segments.len() == 1
                && let Some(doc_analysis) = self.editor_analysis(document)
                && let Some(span) =
                    find_same_file_definition(doc_analysis, doc_source, &segments[0])
            {
                return Some(ResolvedLinkTarget::Span(span));
            }
        }
        None
    }

    fn loaded_project_for_source(
        &self,
        source: SourceId,
    ) -> Option<(
        &Arc<rils_frontend::ProjectSemanticSnapshot>,
        &ProjectSemanticIndex,
    )> {
        if let Some(project) = self.project_for_source(source)
            && let Some(snapshot) = self.project_snapshot(project)
            && let Some(index) = self.project_semantics(project)
            && index.module(source).is_some()
        {
            return Some((snapshot, index));
        }
        for project in &self.projects {
            if let Some(snapshot) = self.project_snapshot(project)
                && let Some(index) = self.project_semantics(project)
                && index.module(source).is_some()
            {
                return Some((snapshot, index));
            }
        }
        None
    }
}

enum ResolvedLinkTarget {
    Span(Span),
    Source(SourceId),
}

fn resolve_in_declarations(
    decls: &DeclarationTypeResolver,
    index: Option<&ProjectSemanticIndex>,
    module: &[String],
    segments: &[String],
    doc_source: SourceId,
) -> Option<ResolvedLinkTarget> {
    if let Some(export) = decls.resolve_export(module, segments) {
        if export.kind == SymbolKind::Module {
            if let Some(target_module) = export.target_module.as_deref()
                && let Some(index) = index
                && let Some(source) = index
                    .module_graph()
                    .modules()
                    .find(|module| module.path == target_module)
                    .and_then(|module| module.source)
            {
                return Some(ResolvedLinkTarget::Source(source));
            }
            if let Some(span) = export
                .span
                .filter(|span| !span.source.is_generated() && span.start < span.end)
            {
                return Some(ResolvedLinkTarget::Span(span));
            }
        } else if let Some(span) = export
            .span
            .filter(|span| !span.source.is_generated() && span.start < span.end)
        {
            return Some(ResolvedLinkTarget::Span(span));
        }
    }
    if segments.len() >= 2 {
        let owner = segments[..segments.len() - 1].join("::");
        let member = &segments[segments.len() - 1];
        for (name, _, _, span) in decls.path_completions(&owner, module, doc_source) {
            if name == *member
                && let Some(span) =
                    span.filter(|span| !span.source.is_generated() && span.start < span.end)
            {
                return Some(ResolvedLinkTarget::Span(span));
            }
        }
    }
    None
}

fn find_same_file_definition(
    analysis: &DocumentAnalysis,
    doc_source: SourceId,
    name: &str,
) -> Option<Span> {
    analysis.symbols.iter().find_map(|symbol| {
        (symbol.is_definition
            && symbol.span.source == doc_source
            && symbol.name == name
            && symbol.kind != SymbolKind::Parameter
            && !symbol.span.source.is_generated()
            && symbol.span.start < symbol.span.end)
            .then_some(symbol.span)
    })
}

fn line_number_1based(text: &str, byte_offset: usize) -> usize {
    let offset = floor_char_boundary(text, byte_offset.min(text.len()));
    text[..offset].bytes().filter(|&byte| byte == b'\n').count() + 1
}

fn parse_doc_link_segments(raw_target: &str) -> Option<Vec<String>> {
    let mut target = raw_target.trim();
    for prefix in [
        "struct@", "enum@", "trait@", "fn@", "mod@", "type@", "const@", "static@", "macro@",
    ] {
        if let Some(stripped) = target.strip_prefix(prefix) {
            target = stripped.trim();
            break;
        }
    }
    if let Some(stripped) = target.strip_suffix("()") {
        target = stripped;
    } else if let Some(stripped) = target.strip_suffix('!') {
        target = stripped;
    }
    target = target.strip_prefix("::").unwrap_or(target);
    if target.is_empty() {
        return None;
    }
    let segments: Vec<String> = target.split("::").map(str::to_owned).collect();
    segments
        .iter()
        .all(|seg| {
            !seg.is_empty()
                && seg
                    .chars()
                    .all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
        })
        .then_some(segments)
}

/// Rewrite Rustdoc intra-doc links in `markdown` while preserving fenced code blocks,
/// inline code spans, and standard Markdown links.
pub(super) fn rewrite_intra_doc_links(
    markdown: &str,
    resolver: impl Fn(&str) -> Option<String>,
) -> String {
    let defined_refs = collect_defined_reference_labels(markdown);
    let mut out = String::with_capacity(markdown.len());
    let mut fence: Option<(u8, usize)> = None;

    for (line_idx, line) in markdown.split('\n').enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        if let Some((fence_byte, fence_len)) = fence {
            out.push_str(line);
            if is_closing_fence(line, fence_byte, fence_len) {
                fence = None;
            }
            continue;
        }
        if let Some((fence_byte, fence_len)) = opening_fence(line) {
            fence = Some((fence_byte, fence_len));
            if line.trim().len() == fence_len {
                out.push_str(line.trim_end());
                out.push_str("rils");
            } else {
                out.push_str(line);
            }
            continue;
        }
        rewrite_line(line, &defined_refs, &resolver, &mut out);
    }
    out
}

fn collect_defined_reference_labels(markdown: &str) -> HashSet<String> {
    let mut refs = HashSet::new();
    let mut fence: Option<(u8, usize)> = None;
    for line in markdown.lines() {
        if let Some((fence_byte, fence_len)) = fence {
            if is_closing_fence(line, fence_byte, fence_len) {
                fence = None;
            }
            continue;
        }
        if let Some(opened) = opening_fence(line) {
            fence = Some(opened);
            continue;
        }
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix('[')
            && let Some((label, dest)) = rest.split_once("]:")
            && !label.trim().is_empty()
            && !dest.trim().is_empty()
        {
            refs.insert(label.trim().to_ascii_lowercase());
        }
    }
    refs
}

fn opening_fence(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start();
    let bytes = trimmed.as_bytes();
    let first = *bytes.first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = bytes.iter().take_while(|&&b| b == first).count();
    (count >= 3).then_some((first, count))
}

fn is_closing_fence(line: &str, fence_byte: u8, min_len: usize) -> bool {
    let trimmed = line.trim();
    let bytes = trimmed.as_bytes();
    bytes.len() >= min_len && bytes.iter().all(|&b| b == fence_byte)
}

fn rewrite_line(
    line: &str,
    defined_refs: &HashSet<String>,
    resolver: &impl Fn(&str) -> Option<String>,
    out: &mut String,
) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => {
                let next_end = next_char_end(line, i + 1);
                out.push_str(&line[i..next_end]);
                i = next_end;
            }
            b'`' => {
                let end = skip_inline_code(line, i);
                out.push_str(&line[i..end]);
                i = end;
            }
            b'[' => {
                // Skip Markdown images `![alt](src)`.
                if i > 0 && bytes[i - 1] == b'!' {
                    out.push('[');
                    i += 1;
                    continue;
                }
                let Some(close) = find_closing_bracket(line, i) else {
                    out.push('[');
                    i += 1;
                    continue;
                };
                let inner = &line[i + 1..close];
                let after = close + 1;
                if bytes.get(after) == Some(&b'(')
                    && let Some(paren_close) = find_closing_paren(line, after)
                {
                    let dest = &line[after + 1..paren_close];
                    if let Some(target) = unwrap_single_backtick(dest.trim()) {
                        if let Some(url) = resolver(target) {
                            out.push('[');
                            out.push_str(inner);
                            out.push_str("](");
                            out.push_str(&url);
                            out.push(')');
                        } else {
                            out.push_str(inner);
                        }
                        i = paren_close + 1;
                        continue;
                    }
                    out.push_str(&line[i..=paren_close]);
                    i = paren_close + 1;
                    continue;
                }
                if bytes.get(after) == Some(&b'[')
                    && let Some(ref_close) = find_closing_bracket(line, after)
                {
                    let ref_label = &line[after + 1..ref_close];
                    if !defined_refs.contains(&ref_label.trim().to_ascii_lowercase())
                        && let Some(target) = unwrap_single_backtick(ref_label.trim())
                    {
                        if let Some(url) = resolver(target) {
                            out.push('[');
                            out.push_str(inner);
                            out.push_str("](");
                            out.push_str(&url);
                            out.push(')');
                        } else {
                            out.push_str(inner);
                        }
                        i = ref_close + 1;
                        continue;
                    }
                    out.push_str(&line[i..=ref_close]);
                    i = ref_close + 1;
                    continue;
                }
                if !defined_refs.contains(&inner.trim().to_ascii_lowercase())
                    && let Some(target) = unwrap_single_backtick(inner.trim())
                {
                    if let Some(url) = resolver(target) {
                        out.push('[');
                        out.push_str(inner);
                        out.push_str("](");
                        out.push_str(&url);
                        out.push(')');
                    } else {
                        out.push_str(inner);
                    }
                    i = close + 1;
                    continue;
                }
                out.push('[');
                i += 1;
            }
            _ => {
                let end = next_char_end(line, i);
                out.push_str(&line[i..end]);
                i = end;
            }
        }
    }
}

fn next_char_end(text: &str, start: usize) -> usize {
    text[start..]
        .chars()
        .next()
        .map_or(text.len(), |ch| start + ch.len_utf8())
}

fn skip_inline_code(line: &str, start: usize) -> usize {
    let bytes = line.as_bytes();
    let ticks = bytes[start..].iter().take_while(|&&b| b == b'`').count();
    let mut j = start + ticks;
    while j < bytes.len() {
        if bytes[j] == b'`' {
            let run = bytes[j..].iter().take_while(|&&b| b == b'`').count();
            if run == ticks {
                return j + run;
            }
            j += run;
        } else {
            j = next_char_end(line, j);
        }
    }
    start + ticks
}

fn find_closing_bracket(line: &str, open: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = open + 1;
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i = next_char_end(line, i + 1),
            b'`' => i = skip_inline_code(line, i),
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
                i += 1;
            }
            _ => i = next_char_end(line, i),
        }
    }
    None
}

fn find_closing_paren(line: &str, open: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = open + 1;
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i = next_char_end(line, i + 1),
            b'`' => i = skip_inline_code(line, i),
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
                i += 1;
            }
            _ => i = next_char_end(line, i),
        }
    }
    None
}

fn unwrap_single_backtick(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('`')?.strip_suffix('`')?;
    (!inner.is_empty() && !inner.contains('`')).then_some(inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_resolved_and_unresolved_intra_doc_links_without_touching_code_or_urls() {
        let md = concat!(
            "See [`TomlDoc`], [`Unknown`], [parser](`toml::parse`), [root][`TomlDoc::root`], ",
            "[web](https://example.com), [ref], and [OPTIONS].\n",
            "\n",
            "Inline ``[`TomlDoc`]`` must stay untouched.\n",
            "\n",
            "```rils\n",
            "let x = [`TomlDoc`];\n",
            "```\n",
            "\n",
            "[ref]: https://example.org\n",
        );
        let rewritten = rewrite_intra_doc_links(md, |target| match target {
            "TomlDoc" => Some("file:///dom.rils#L10".to_owned()),
            "toml::parse" => Some("file:///parser.rils#L50".to_owned()),
            "TomlDoc::root" => Some("file:///dom.rils#L20".to_owned()),
            _ => None,
        });
        assert!(
            rewritten.contains("See [`TomlDoc`](file:///dom.rils#L10), `Unknown`, [parser](file:///parser.rils#L50), [root](file:///dom.rils#L20), [web](https://example.com), [ref], and [OPTIONS]."),
            "{rewritten}"
        );
        assert!(
            rewritten.contains("Inline ``[`TomlDoc`]`` must stay untouched."),
            "{rewritten}"
        );
        assert!(
            rewritten.contains("```rils\nlet x = [`TomlDoc`];\n```"),
            "{rewritten}"
        );

        let bare_fence =
            rewrite_intra_doc_links("Example:\n```\nlet a = 1;\n```\n```json\n{}\n```", |_| None);
        assert_eq!(
            bare_fence,
            "Example:\n```rils\nlet a = 1;\n```\n```json\n{}\n```"
        );
    }

    #[test]
    fn parses_rustdoc_disambiguators_and_suffixes() {
        assert_eq!(
            parse_doc_link_segments("fn@toml::parse()"),
            Some(vec!["toml".into(), "parse".into()])
        );
        assert_eq!(
            parse_doc_link_segments("macro@println!"),
            Some(vec!["println".into()])
        );
        assert_eq!(
            parse_doc_link_segments("TomlDoc::root"),
            Some(vec!["TomlDoc".into(), "root".into()])
        );
        assert_eq!(parse_doc_link_segments("not a path"), None);
    }
}
