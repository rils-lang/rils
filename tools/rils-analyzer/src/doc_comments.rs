//! Rust-style Markdown doc-comment extraction (`///` outer and `//!` inner) for LSP surfaces.
use super::*;

impl Server {
    /// Return the live editor text for `source`, falling back to the compilation
    /// session's indexed source text (covering unopened project files and
    /// external dependency packages).
    pub(super) fn source_text(&self, source: SourceId) -> Option<&str> {
        if source == SourceId::UNKNOWN || source.is_generated() {
            return None;
        }
        if let Some(doc) = self.documents.values().find(|doc| doc.source_id == source) {
            return Some(doc.text.as_str());
        }
        self.compilation.sources().source_text(source)
    }

    /// Extract outer `///` Markdown documentation attached to the item at `def_span`.
    pub(super) fn symbol_doc(&self, kind: SymbolKind, def_span: Span) -> Option<String> {
        if kind == SymbolKind::Parameter || def_span.source.is_generated() {
            return None;
        }
        let text = self.source_text(def_span.source)?;
        let raw = extract_outer_doc(text, def_span, kind)?;
        Some(self.render_doc_markdown(def_span.source, raw))
    }

    /// Resolve Markdown documentation for a `SelectedMethod`, preferring built-in
    /// docs, then the selected `impl` method's `///` doc, and finally falling back
    /// to the declaring `trait` method's `///` doc.
    pub(super) fn selected_method_doc(
        &self,
        document: &Document,
        method: &rils_frontend::analysis::SelectedMethod,
        member_name: &str,
    ) -> Option<String> {
        if !method.hover.documentation.trim().is_empty() {
            return Some(method.hover.documentation.trim().to_owned());
        }
        if let Some(doc) = method
            .definition
            .and_then(|span| self.symbol_doc(SymbolKind::Method, span))
        {
            return Some(doc);
        }
        if let Some(trait_type) = &method.trait_type
            && let Some(decls) = self.completion_declarations(document)
            && let Some(trait_span) = decls.trait_member_span(trait_type, member_name)
        {
            return self.symbol_doc(SymbolKind::Method, trait_span);
        }
        None
    }

    /// Extract combined outer `///` (on `decl_span`) and inner `//!` (inside
    /// `target_source` or inline `mod name { //! ... }`) documentation for a module.
    pub(super) fn module_doc(
        &self,
        target_source: Option<SourceId>,
        decl_span: Option<Span>,
    ) -> Option<String> {
        let outer = decl_span.and_then(|span| self.symbol_doc(SymbolKind::Module, span));
        let inner = target_source
            .and_then(|source| {
                let raw = extract_inner_file_doc(self.source_text(source)?)?;
                Some(self.render_doc_markdown(source, raw))
            })
            .or_else(|| {
                decl_span.and_then(|span| {
                    let raw = extract_inner_module_doc(self.source_text(span.source)?, span)?;
                    Some(self.render_doc_markdown(span.source, raw))
                })
            });
        combine_docs(outer, inner)
    }

    /// Extract inner `//!` crate documentation from a dependency package's root file.
    pub(super) fn dependency_crate_doc(
        &self,
        current_source: SourceId,
        crate_name: &str,
    ) -> Option<String> {
        let project = self.project_for_source(current_source)?;
        let index = self.project_semantics(project)?;
        let source = index
            .module_graph()
            .modules()
            .find(|module| module.path == crate_name)
            .and_then(|module| module.source)?;
        let text = self.source_text(source)?;
        let raw = extract_inner_file_doc(text)?;
        Some(self.render_doc_markdown(source, raw))
    }

    /// Extract inner `//!` crate documentation from the package root owning `current_source`.
    pub(super) fn current_crate_doc(&self, current_source: SourceId) -> Option<String> {
        let root_source = self
            .project_for_source(current_source)
            .and_then(|project| self.project_semantics(project))
            .and_then(|index| {
                let root_path = index
                    .module(current_source)
                    .and_then(|module| index.module_graph().package_name(module.id))
                    .unwrap_or("");
                index
                    .module_graph()
                    .modules()
                    .find(|module| module.path == root_path)
                    .and_then(|module| module.source)
                    .or_else(|| index.entry_source())
            })
            .unwrap_or(current_source);
        let text = self.source_text(root_source)?;
        let raw = extract_inner_file_doc(text)?;
        Some(self.render_doc_markdown(root_source, raw))
    }

    /// Resolve documentation for a module `SymbolOccurrence` (such as `mod foo;`
    /// or `use crate::foo;`).
    pub(super) fn module_symbol_doc(
        &self,
        current_source: SourceId,
        symbol: &SymbolOccurrence,
    ) -> Option<String> {
        let decl_span = symbol
            .definition_span
            .or(symbol.is_definition.then_some(symbol.span));
        let mut target_source =
            self.resolve_module_source_for_symbol(current_source, symbol, decl_span);
        let mut standalone_inner = None;
        if target_source.is_none()
            && let Some(decl_span) = decl_span
            && let Some(owner_doc) = self
                .documents
                .values()
                .find(|doc| doc.source_id == decl_span.source)
            && let Some(target_uri) = owner_doc.editor.mod_targets.get(&decl_span)
        {
            if let Some(target_doc) = self.documents.get(target_uri) {
                target_source = Some(target_doc.source_id);
            } else if let Some(path) = file_uri_to_path(target_uri)
                && let Ok(content) = fs::read_to_string(path)
            {
                standalone_inner = extract_inner_file_doc(&content);
            }
        }
        let outer = decl_span.and_then(|span| self.symbol_doc(SymbolKind::Module, span));
        let inner = target_source
            .and_then(|source| {
                let raw = extract_inner_file_doc(self.source_text(source)?)?;
                Some(self.render_doc_markdown(source, raw))
            })
            .or_else(|| {
                standalone_inner.map(|raw| self.render_doc_markdown(SourceId::UNKNOWN, raw))
            })
            .or_else(|| {
                decl_span.and_then(|span| {
                    let raw = extract_inner_module_doc(self.source_text(span.source)?, span)?;
                    Some(self.render_doc_markdown(span.source, raw))
                })
            });
        combine_docs(outer, inner)
    }

    /// Resolve documentation for an `ExternalModuleExport` (used by qualified
    /// module hover and project/module completions).
    pub(super) fn export_doc(
        &self,
        current_source: SourceId,
        export: &rils_frontend::analysis::ExternalModuleExport,
    ) -> Option<String> {
        if export.kind == SymbolKind::Module {
            if export.module_path.is_empty()
                && self
                    .project_for_source(current_source)
                    .and_then(|project| self.project_semantics(project))
                    .is_some_and(|index| index.module_graph().is_dependency_package(&export.name))
            {
                return self.dependency_crate_doc(current_source, &export.name);
            }
            let target_source = export
                .target_module
                .as_deref()
                .and_then(|target| self.module_source_by_path(current_source, target))
                .or_else(|| {
                    export
                        .span
                        .filter(|span| span.start == span.end)
                        .map(|span| span.source)
                });
            let decl_span = export.span.filter(|span| span.start < span.end);
            return self.module_doc(target_source, decl_span);
        }
        let span = export.span?;
        self.symbol_doc(export.kind, span)
    }

    /// Look up the `SourceId` for a module path within `current_source`'s project.
    pub(super) fn module_source_by_path(
        &self,
        current_source: SourceId,
        target_path: &str,
    ) -> Option<SourceId> {
        let project = self.project_for_source(current_source)?;
        let index = self.project_semantics(project)?;
        index
            .module_graph()
            .modules()
            .find(|module| module.path == target_path)
            .and_then(|module| module.source)
    }

    fn resolve_module_source_for_symbol(
        &self,
        current_source: SourceId,
        symbol: &SymbolOccurrence,
        decl_span: Option<Span>,
    ) -> Option<SourceId> {
        let project = self.project_for_source(current_source)?;
        let index = self.project_semantics(project)?;
        if let Some(detail_path) = symbol
            .detail
            .as_deref()
            .and_then(|detail| detail.strip_prefix("module "))
            && let Some(source) = index
                .module_graph()
                .modules()
                .find(|module| module.path == detail_path)
                .and_then(|module| module.source)
        {
            return Some(source);
        }
        if let Some(decl_span) = decl_span
            && let Some(parent_module) = index.module(decl_span.source)
        {
            let child_path = if parent_module.path.is_empty() {
                symbol.name.clone()
            } else {
                format!("{}::{}", parent_module.path, symbol.name)
            };
            if let Some(source) = index
                .module_graph()
                .modules()
                .find(|module| module.path == child_path)
                .and_then(|module| module.source)
            {
                return Some(source);
            }
        }
        None
    }
}

pub(super) fn markdown_doc(doc: &str) -> Value {
    json!({
        "kind": "markdown",
        "value": doc,
    })
}

fn combine_docs(outer: Option<String>, inner: Option<String>) -> Option<String> {
    match (outer, inner) {
        (Some(outer), Some(inner)) => Some(format!("{outer}\n\n{inner}")),
        (Some(doc), None) | (None, Some(doc)) => Some(doc),
        (None, None) => None,
    }
}

/// Extract outer `///` Markdown documentation immediately preceding `span`.
pub(super) fn extract_outer_doc(text: &str, span: Span, kind: SymbolKind) -> Option<String> {
    if kind == SymbolKind::Parameter
        || span.source.is_generated()
        || span.start >= text.len()
        || span.start == span.end
    {
        return None;
    }
    let start = floor_char_boundary(text, span.start);
    let (before, prefix) = text[..start].rsplit_once('\n')?;
    // A preceding doc comment belongs only to the item starting this line.
    if prefix.contains(['{', '}', ';', ',']) || !valid_declaration_prefix(prefix, kind) {
        return None;
    }
    let lines: Vec<&str> = before.lines().collect();
    let mut collected = Vec::new();
    let mut index = lines.len();
    while index > 0 {
        index -= 1;
        let trimmed_start = lines[index].trim_start();
        let trimmed = trimmed_start.trim_end();
        if trimmed_start.starts_with("///") && !trimmed_start.starts_with("////") {
            collected.push(&trimmed_start[3..]);
        } else if trimmed.ends_with(']')
            && let Some(attr_start) = find_attribute_start(&lines, index)
        {
            index = attr_start;
        } else if trimmed.is_empty() {
            if collected.is_empty() {
                continue;
            }
            break;
        } else {
            break;
        }
    }
    if collected.is_empty() {
        return None;
    }
    collected.reverse();
    format_doc_lines(&collected)
}

/// Extract inner `//!` Markdown documentation from the top of a file or module body.
pub(super) fn extract_inner_file_doc(text: &str) -> Option<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut collected = Vec::new();
    for line in text.lines() {
        let trimmed_start = line.trim_start();
        if let Some(doc) = trimmed_start.strip_prefix("//!") {
            collected.push(doc);
        } else if trimmed_start.is_empty() && collected.is_empty() {
            continue;
        } else {
            break;
        }
    }
    if collected.is_empty() {
        return None;
    }
    format_doc_lines(&collected)
}

/// Extract inner `//!` Markdown documentation from an inline `mod name { //! ... }` block.
pub(super) fn extract_inner_module_doc(text: &str, mod_span: Span) -> Option<String> {
    if mod_span.source.is_generated() || mod_span.end > text.len() {
        return None;
    }
    let end = floor_char_boundary(text, mod_span.end);
    let rest = text.get(end..)?;
    for (index, ch) in rest.char_indices() {
        if ch.is_whitespace() {
            continue;
        }
        if ch == '{' {
            return extract_inner_file_doc(&rest[index + ch.len_utf8()..]);
        }
        // External `mod foo;` or unexpected syntax.
        return None;
    }
    None
}

/// Dedent raw `///` / `//!` comment payloads following Rustdoc's common-indent rule,
/// preserving Markdown headings, lists, tables, blockquotes, and fenced code blocks.
pub(super) fn format_doc_lines(raw_lines: &[&str]) -> Option<String> {
    let min_indent = raw_lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            line.bytes()
                .take_while(|byte| *byte == b' ' || *byte == b'\t')
                .count()
        })
        .min()
        .unwrap_or(0);
    let mut lines: Vec<&str> = raw_lines
        .iter()
        .map(|line| {
            if line.trim().is_empty() {
                ""
            } else {
                &line[min_indent..]
            }
        })
        .collect();
    while lines.first().is_some_and(|line| line.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn valid_declaration_prefix(prefix: &str, kind: SymbolKind) -> bool {
    let trimmed = prefix.trim();
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    match kind {
        SymbolKind::Parameter => false,
        SymbolKind::Variable => matches!(
            words.as_slice(),
            [.., "const"] | [.., "static"] | [.., "static", "mut"]
        ),
        SymbolKind::Function | SymbolKind::Method => words.last() == Some(&"fn"),
        SymbolKind::Type => matches!(words.last(), Some(&"struct" | &"enum" | &"type")),
        SymbolKind::Trait => words.last() == Some(&"trait"),
        SymbolKind::Module => words.last() == Some(&"mod"),
        SymbolKind::Macro => words.last() == Some(&"macro"),
        SymbolKind::Field => is_empty_or_visibility(trimmed),
        SymbolKind::Variant => trimmed.is_empty(),
    }
}

fn is_empty_or_visibility(trimmed: &str) -> bool {
    trimmed.is_empty()
        || trimmed == "pub"
        || (trimmed.starts_with("pub")
            && trimmed[3..].trim_start().starts_with('(')
            && trimmed.ends_with(')'))
}

fn find_attribute_start(lines: &[&str], end_index: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut idx = end_index;
    loop {
        let line = lines[idx].trim();
        for ch in line.chars().rev() {
            match ch {
                ']' => depth += 1,
                '[' => {
                    if depth == 0 {
                        return None;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        if depth == 0 {
            return line.starts_with("#[").then_some(idx);
        }
        if idx == 0 {
            return None;
        }
        idx -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span_of(source: &str, needle: &str) -> Span {
        let start = source.find(needle).expect("needle present");
        Span::in_source(SourceId::new(1), start, start + needle.len())
    }

    #[test]
    fn dedents_common_indent_and_preserves_markdown_blocks() {
        let source = "\
/// # Title
///
/// - item 1
///   - nested
///
/// ```rils
/// let x = 1;
///     let y = 2;
/// ```
pub fn demo() {}
";
        let doc = extract_outer_doc(source, span_of(source, "demo"), SymbolKind::Function)
            .expect("doc comment");
        assert_eq!(
            doc,
            "# Title\n\n- item 1\n  - nested\n\n```rils\nlet x = 1;\n    let y = 2;\n```"
        );
    }

    #[test]
    fn excludes_four_slash_comments_and_regular_comments() {
        let source = "\
//// Not a doc comment
fn first() {}

/// Real doc
// intervening regular comment
fn second() {}
";
        assert_eq!(
            extract_outer_doc(source, span_of(source, "first"), SymbolKind::Function),
            None
        );
        assert_eq!(
            extract_outer_doc(source, span_of(source, "second"), SymbolKind::Function),
            None
        );
    }

    #[test]
    fn skips_single_and_multiline_attributes() {
        let source = "\
/// Outer doc above derive.
#[derive(
    Debug,
    Clone,
)]
pub struct Widget {
    /// Field doc.
    pub count: i32,
}
";
        assert_eq!(
            extract_outer_doc(source, span_of(source, "Widget"), SymbolKind::Type).as_deref(),
            Some("Outer doc above derive.")
        );
        assert_eq!(
            extract_outer_doc(source, span_of(source, "count"), SymbolKind::Field).as_deref(),
            Some("Field doc.")
        );
    }

    #[test]
    fn accepts_const_and_static_but_rejects_local_let_and_parameters() {
        let source = "\
/// Constant doc.
pub const MAX: i32 = 10;

/// Static doc.
static mut COUNTER: i32 = 0;

fn main() {
    /// Ignored local doc.
    let local = 1;
}
";
        assert_eq!(
            extract_outer_doc(source, span_of(source, "MAX"), SymbolKind::Variable).as_deref(),
            Some("Constant doc.")
        );
        assert_eq!(
            extract_outer_doc(source, span_of(source, "COUNTER"), SymbolKind::Variable).as_deref(),
            Some("Static doc.")
        );
        assert_eq!(
            extract_outer_doc(source, span_of(source, "local"), SymbolKind::Variable),
            None
        );
    }

    #[test]
    fn extracts_inner_file_and_inline_module_docs() {
        let file = "\n//! Crate title.\n//!\n//! Details here.\n\npub fn hi() {}\n";
        assert_eq!(
            extract_inner_file_doc(file).as_deref(),
            Some("Crate title.\n\nDetails here.")
        );

        let inline = "\
/// Outer mod doc.
pub mod helpers {
    //! Inner mod doc.
    pub fn run() {}
}
";
        let span = span_of(inline, "helpers");
        assert_eq!(
            extract_outer_doc(inline, span, SymbolKind::Module).as_deref(),
            Some("Outer mod doc.")
        );
        assert_eq!(
            extract_inner_module_doc(inline, span).as_deref(),
            Some("Inner mod doc.")
        );
    }
}
