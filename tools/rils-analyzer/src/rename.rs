//! Semantic symbol rename (`textDocument/prepareRename` and `textDocument/rename`).
use std::collections::BTreeMap;

use rils_frontend::{SymbolId, token::TokenKind};

use super::*;

#[derive(Clone, Debug)]
struct RenameTarget {
    old_name: String,
    kind: SymbolKind,
    cursor_span: Span,
    /// All semantic `SymbolId`s belonging to this rename family (normally 1; multiple when
    /// renaming a user-defined trait method across its trait declaration and impl blocks).
    target_ids: HashSet<SymbolId>,
    /// All defining spans belonging to this rename family.
    def_spans: HashSet<Span>,
    /// Owner type `SymbolId` when renaming a `SymbolKind::Field` (used to expand shorthand
    /// record patterns `Point { x }` -> `Point { new_x: x }`).
    field_owner_type_id: Option<SymbolId>,
    /// When `true`, restrict scanning to `cursor_source` (locals and parameters).
    local_only: bool,
    cursor_source: SourceId,
}

type TraitMethodFamily = Vec<(Span, Option<SymbolId>)>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct RawTextEdit {
    start: usize,
    end: usize,
    new_text: String,
}

impl Server {
    pub(super) fn prepare_rename(&self, params: &Value) -> Result<Value, AnyError> {
        let (_uri, document, offset) = self.document_and_offset(params)?;
        let Some(target) = self.resolve_rename_target(
            &string_at(params, &["textDocument", "uri"])?,
            document,
            offset,
        )?
        else {
            return Ok(Value::Null);
        };
        Ok(json!({
            "range": range(&document.text, target.cursor_span),
            "placeholder": target.old_name,
        }))
    }

    pub(super) fn rename(&self, params: &Value) -> Result<Value, AnyError> {
        let raw_uri = string_at(params, &["textDocument", "uri"])?;
        let new_name = string_at(params, &["newName"])?;
        validate_new_identifier(&new_name)?;

        let (_uri, document, offset) = self.document_and_offset(params)?;
        let Some(target) = self.resolve_rename_target(&raw_uri, document, offset)? else {
            return Err(Box::new(io::Error::new(
                io::ErrorKind::InvalidData,
                "symbol at cursor cannot be renamed",
            )));
        };

        let mut edits_by_uri: BTreeMap<String, Vec<RawTextEdit>> = BTreeMap::new();
        for (candidate_uri, candidate_doc) in &self.documents {
            if target.local_only && candidate_doc.source_id != target.cursor_source {
                continue;
            }
            let Some(candidate_analysis) = analysis(candidate_doc) else {
                continue;
            };
            let candidate_program = self.parsed_document(candidate_doc);
            let mut file_edits = Vec::new();
            for candidate in &candidate_analysis.symbols {
                if !self.symbol_matches_rename_target(candidate, candidate_analysis, &target) {
                    continue;
                }
                if candidate_doc
                    .text
                    .get(candidate.span.start..candidate.span.end)
                    != Some(target.old_name.as_str())
                {
                    // Skip aliases (e.g. `use m::foo as bar;`) and derive-generated anchors whose
                    // span text does not match the renamed identifier.
                    continue;
                }
                let edit = rename_edit_for_symbol(
                    candidate,
                    candidate_analysis,
                    candidate_program.as_ref(),
                    &candidate_doc.text,
                    &target.old_name,
                    &new_name,
                );
                file_edits.push(edit);
            }

            // Expand shorthand record pattern fields (`Point { x }` -> `Point { new_x: x }`)
            // when renaming a struct field, because frontend intentionally omits duplicate Field
            // occurrences on shorthand bindings to keep semantic tokens clean.
            if target.kind == SymbolKind::Field
                && let Some(owner_id) = target.field_owner_type_id
                && let Some(program) = &candidate_program
            {
                collect_shorthand_field_pattern_edits(
                    &program.statements,
                    candidate_analysis,
                    owner_id,
                    &target.old_name,
                    &new_name,
                    &candidate_doc.text,
                    &mut file_edits,
                );
            }

            // Ensure every defining span in `target.def_spans` located in this document is edited
            // even if a definition site had a slightly different lookup path.
            for &def_span in &target.def_spans {
                let already_covered = file_edits
                    .iter()
                    .any(|edit| edit.start <= def_span.start && def_span.end <= edit.end);
                if !already_covered
                    && def_span.source == candidate_doc.source_id
                    && candidate_doc.text.get(def_span.start..def_span.end)
                        == Some(target.old_name.as_str())
                {
                    file_edits.push(RawTextEdit {
                        start: def_span.start,
                        end: def_span.end,
                        new_text: new_name.clone(),
                    });
                }
            }

            if file_edits.is_empty() {
                continue;
            }
            file_edits.sort_by(|left, right| {
                left.start
                    .cmp(&right.start)
                    .then_with(|| left.end.cmp(&right.end))
                    .then_with(|| left.new_text.cmp(&right.new_text))
            });
            file_edits.dedup();

            // Safety check: refuse overlapping conflicting edits within one document.
            for pair in file_edits.windows(2) {
                if pair[0].end > pair[1].start {
                    return Err(Box::new(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "conflicting overlapping rename edits",
                    )));
                }
            }

            edits_by_uri.insert(candidate_uri.clone(), file_edits);
        }

        if edits_by_uri.is_empty() {
            return Err(Box::new(io::Error::new(
                io::ErrorKind::InvalidData,
                "symbol at cursor cannot be renamed",
            )));
        }

        let mut changes = serde_json::Map::new();
        for (uri, edits) in edits_by_uri {
            let Some(doc) = self.documents.get(&uri) else {
                continue;
            };
            let lsp_edits = edits
                .into_iter()
                .map(|edit| {
                    json!({
                        "range": range(&doc.text, Span::in_source(doc.source_id, edit.start, edit.end)),
                        "newText": edit.new_text,
                    })
                })
                .collect::<Vec<_>>();
            changes.insert(uri, Value::Array(lsp_edits));
        }

        Ok(json!({ "changes": changes }))
    }

    fn resolve_rename_target(
        &self,
        raw_uri: &str,
        document: &Document,
        offset: usize,
    ) -> Result<Option<RenameTarget>, AnyError> {
        let uri = normalize_document_uri(raw_uri);
        let Some(current_analysis) = analysis(document) else {
            return Ok(None);
        };

        // At a shorthand record pattern (`Point { x }`), prefer the local Variable binding or
        // the Field occurrence consistently; pick non-derive real source tokens covering `offset`.
        let mut covering = current_analysis
            .symbols
            .iter()
            .filter(|symbol| {
                symbol.span.start <= offset
                    && offset <= symbol.span.end
                    && document.text.get(symbol.span.start..symbol.span.end)
                        == Some(symbol.name.as_str())
            })
            .collect::<Vec<_>>();
        if covering.is_empty() {
            return Ok(None);
        }
        // Prefer field/method/type/function/variable definitions over duplicate entries at same span.
        covering.sort_by_key(|s| !s.is_definition);
        let symbol = covering[0];

        if matches!(symbol.name.as_str(), "self" | "Self" | "_") {
            return Ok(None);
        }
        if symbol.external_function.is_some() {
            return Ok(None);
        }

        // Resolve method call sites via `selected_method` when available.
        let selected_method_def = current_analysis
            .selected_method(symbol.span)
            .and_then(|method| method.definition);
        if symbol.kind == SymbolKind::Method
            && current_analysis.selected_method(symbol.span).is_some()
            && selected_method_def.is_none()
        {
            // Native / built-in method with no workspace source definition.
            return Ok(None);
        }

        let mut target_id = if symbol.is_definition {
            symbol.definition_id.or(symbol.symbol_id)
        } else {
            self.project_symbol_id(&uri, document, offset, symbol.kind)
                .or(symbol.definition_id)
                .or(symbol.symbol_id)
        };

        let def_span = selected_method_def
            .or(symbol.definition_span)
            .or_else(|| target_id.and_then(|id| self.find_definition_span_by_id(id)));

        // If we resolved a method definition span via `selected_method`, fetch its exact `SymbolId`.
        if let Some(span) = def_span
            && let Some(def_doc) = self.document_for_source(span.source)
            && let Some(def_analysis) = analysis(def_doc)
            && let Some(def) = def_analysis.def_map.definition_at(span)
        {
            target_id = Some(def.id);
        }

        let Some(def_span) = def_span else {
            return Ok(None);
        };
        let Some(def_doc) = self.document_for_source(def_span.source) else {
            // Definition is outside workspace (builtin / host / virtual).
            return Ok(None);
        };
        if def_doc.text.get(def_span.start..def_span.end) != Some(symbol.name.as_str()) {
            // Synthetic / derive-generated definition anchor.
            return Ok(None);
        }

        if symbol.kind == SymbolKind::Module && is_external_file_module(&def_doc.text, def_span) {
            return Err(Box::new(io::Error::new(
                io::ErrorKind::InvalidData,
                "renaming file-backed modules is not supported",
            )));
        }

        let mut target_ids = HashSet::new();
        if let Some(id) = target_id {
            target_ids.insert(id);
        }
        let mut def_spans = HashSet::from([def_span]);

        // For methods declared in a trait or `impl Trait for Type`, expand to the entire user
        // trait method family or reject if the trait is built-in/external.
        if symbol.kind == SymbolKind::Method
            && let Some(family) =
                self.resolve_trait_method_family(def_doc, def_span, &symbol.name)?
        {
            for (span, id) in family {
                def_spans.insert(span);
                if let Some(id) = id {
                    target_ids.insert(id);
                }
            }
        }

        if target_ids.is_empty() && def_spans.is_empty() {
            return Ok(None);
        }

        let field_owner_type_id = (symbol.kind == SymbolKind::Field)
            .then(|| self.resolve_field_owner_type_id(def_doc, def_span))
            .flatten();

        let is_const_or_static = analysis(def_doc)
            .and_then(|def_analysis| {
                def_analysis
                    .symbols
                    .iter()
                    .find(|candidate| candidate.is_definition && candidate.span == def_span)
                    .and_then(|candidate| candidate.detail.as_deref())
            })
            .or(symbol.detail.as_deref())
            .is_some_and(|detail| detail.contains("const ") || detail.contains("static "));
        let local_only = matches!(symbol.kind, SymbolKind::Parameter)
            || (symbol.kind == SymbolKind::Variable && !is_const_or_static);

        Ok(Some(RenameTarget {
            old_name: symbol.name.clone(),
            kind: symbol.kind,
            cursor_span: symbol.span,
            target_ids,
            def_spans,
            field_owner_type_id,
            local_only,
            cursor_source: document.source_id,
        }))
    }

    fn symbol_matches_rename_target(
        &self,
        candidate: &SymbolOccurrence,
        candidate_analysis: &DocumentAnalysis,
        target: &RenameTarget,
    ) -> bool {
        if candidate
            .symbol_id
            .is_some_and(|id| target.target_ids.contains(&id))
            || candidate
                .definition_id
                .is_some_and(|id| target.target_ids.contains(&id))
        {
            return true;
        }
        if candidate
            .definition_span
            .is_some_and(|span| target.def_spans.contains(&span))
        {
            return true;
        }
        if target.kind == SymbolKind::Method
            && candidate_analysis
                .selected_method(candidate.span)
                .and_then(|method| method.definition)
                .is_some_and(|span| target.def_spans.contains(&span))
        {
            return true;
        }
        false
    }

    fn document_for_source(&self, source: SourceId) -> Option<&Document> {
        let uri = self.document_uri_for_source(source)?;
        self.documents.get(uri)
    }

    fn find_definition_span_by_id(&self, id: SymbolId) -> Option<Span> {
        if let Some(def) = self.project_definition_by_id(id) {
            return Some(def.span);
        }
        for document in self.documents.values() {
            let Some(analysis) = analysis(document) else {
                continue;
            };
            if let Some(def) = analysis.def_map.definition(id) {
                return Some(def.span);
            }
        }
        None
    }

    fn resolve_field_owner_type_id(
        &self,
        def_doc: &Document,
        field_span: Span,
    ) -> Option<SymbolId> {
        let program = self.parsed_document(def_doc)?;
        let owner_name_span = find_struct_field_owner_span(&program.statements, field_span)?;
        let def_analysis = analysis(def_doc)?;
        def_analysis
            .def_map
            .definition_at(owner_name_span)
            .map(|def| def.id)
    }

    /// Checks whether `def_span` is a method declared inside a `trait` or `impl Trait for ...`.
    /// - Returns `Ok(None)` for inherent methods (`impl Type { fn m() }`).
    /// - Returns `Err(InvalidData)` if the method implements a built-in/external trait.
    /// - Returns `Ok(Some(family))` with all `(method_name_span, Option<SymbolId>)` across the
    ///   user trait declaration and all workspace `impl` blocks for that trait.
    fn resolve_trait_method_family(
        &self,
        def_doc: &Document,
        def_span: Span,
        method_name: &str,
    ) -> Result<Option<TraitMethodFamily>, AnyError> {
        let Some(program) = self.parsed_document(def_doc) else {
            return Ok(None);
        };
        let Some(trait_anchor) = find_enclosing_trait_anchor(&program.statements, def_span) else {
            return Ok(None);
        };

        let trait_symbol_id = match trait_anchor {
            TraitAnchor::TraitDecl { name_span } => analysis(def_doc)
                .and_then(|a| a.def_map.definition_at(name_span))
                .map(|d| d.id),
            TraitAnchor::TraitImpl {
                trait_name,
                impl_span,
            } => {
                // Locate the trait symbol reference inside this `impl` header.
                let from_symbol = analysis(def_doc).and_then(|a| {
                    a.symbols.iter().find_map(|sym| {
                        (sym.kind == SymbolKind::Trait
                            && sym.span.start >= impl_span.start
                            && sym.span.end <= impl_span.end
                            && (sym.name == trait_name
                                || trait_name.rsplit("::").next() == Some(sym.name.as_str())))
                        .then(|| sym.definition_id.or(sym.symbol_id))
                        .flatten()
                    })
                });
                let resolved = from_symbol.and_then(|id| {
                    self.find_definition_span_by_id(id)
                        .and_then(|span| self.document_for_source(span.source))
                        .map(|_| id)
                });
                if resolved.is_none() {
                    return Err(Box::new(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "cannot rename method `{method_name}` of external or built-in trait `{trait_name}`"
                        ),
                    )));
                }
                resolved
            }
        };

        let Some(trait_id) = trait_symbol_id else {
            return Err(Box::new(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("cannot resolve trait declaration for method `{method_name}`"),
            )));
        };

        // Collect all workspace trait declarations and `impl` blocks matching `trait_id`.
        let mut family = Vec::new();
        for doc in self.documents.values() {
            let Some(doc_analysis) = analysis(doc) else {
                continue;
            };
            let Some(doc_program) = self.parsed_document(doc) else {
                continue;
            };
            collect_trait_family_methods(
                &doc_program.statements,
                doc_analysis,
                trait_id,
                method_name,
                &mut family,
            );
        }
        Ok(Some(family))
    }
}

enum TraitAnchor {
    TraitDecl { name_span: Span },
    TraitImpl { trait_name: String, impl_span: Span },
}

fn find_enclosing_trait_anchor(statements: &[Stmt], target: Span) -> Option<TraitAnchor> {
    for stmt in statements {
        match stmt {
            Stmt::Trait {
                name_span, methods, ..
            } => {
                if methods.iter().any(|method| method.name_span == target) {
                    return Some(TraitAnchor::TraitDecl {
                        name_span: *name_span,
                    });
                }
            }
            Stmt::Impl {
                trait_name: Some(trait_name),
                methods,
                span,
                ..
            } => {
                if methods.iter().any(|method| method.name_span == target) {
                    return Some(TraitAnchor::TraitImpl {
                        trait_name: trait_name.clone(),
                        impl_span: *span,
                    });
                }
            }
            Stmt::Module {
                statements: Some(body),
                ..
            } => {
                if let Some(found) = find_enclosing_trait_anchor(body, target) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_trait_family_methods(
    statements: &[Stmt],
    doc_analysis: &DocumentAnalysis,
    trait_id: SymbolId,
    method_name: &str,
    out: &mut Vec<(Span, Option<SymbolId>)>,
) {
    for stmt in statements {
        match stmt {
            Stmt::Trait {
                name_span, methods, ..
            } => {
                let matches_trait = doc_analysis
                    .def_map
                    .definition_at(*name_span)
                    .is_some_and(|def| def.id == trait_id);
                if matches_trait {
                    for method in methods {
                        if method.name == method_name {
                            let id = doc_analysis
                                .def_map
                                .definition_at(method.name_span)
                                .map(|d| d.id);
                            out.push((method.name_span, id));
                        }
                    }
                }
            }
            Stmt::Impl {
                trait_name: Some(_),
                methods,
                span,
                ..
            } => {
                let matches_trait = doc_analysis.symbols.iter().any(|sym| {
                    sym.kind == SymbolKind::Trait
                        && sym.span.start >= span.start
                        && sym.span.end <= span.end
                        && (sym.definition_id == Some(trait_id) || sym.symbol_id == Some(trait_id))
                });
                if matches_trait {
                    for method in methods {
                        if method.name == method_name {
                            let id = doc_analysis
                                .def_map
                                .definition_at(method.name_span)
                                .map(|d| d.id);
                            out.push((method.name_span, id));
                        }
                    }
                }
            }
            Stmt::Module {
                statements: Some(body),
                ..
            } => {
                collect_trait_family_methods(body, doc_analysis, trait_id, method_name, out);
            }
            _ => {}
        }
    }
}

fn validate_new_identifier(new_name: &str) -> Result<(), AnyError> {
    let invalid = || {
        Box::new(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("`{new_name}` is not a valid Rils identifier"),
        )) as AnyError
    };
    if new_name.is_empty() || matches!(new_name, "_" | "self" | "Self") {
        return Err(invalid());
    }
    let tokens = lex(new_name).map_err(|_| invalid())?;
    match tokens.as_slice() {
        [token] => match &token.kind {
            TokenKind::Identifier(ident)
                if ident == new_name
                    && token.span.start == 0
                    && token.span.end == new_name.len() =>
            {
                Ok(())
            }
            _ => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

fn is_external_file_module(text: &str, name_span: Span) -> bool {
    text.get(name_span.end..)
        .and_then(|rest| rest.trim_start().chars().next())
        == Some(';')
}

fn mut_keyword_start(text: &str, ident_start: usize) -> Option<usize> {
    let before = text.get(..ident_start)?.trim_end();
    let mut_end = before.len();
    let mut_start = mut_end.checked_sub(3)?;
    if before.get(mut_start..mut_end) != Some("mut") {
        return None;
    }
    if mut_start > 0 {
        let prev = before[..mut_start].chars().next_back()?;
        if prev == '_' || prev.is_alphanumeric() {
            return None;
        }
    }
    Some(mut_start)
}

fn rename_edit_for_symbol(
    candidate: &SymbolOccurrence,
    doc_analysis: &DocumentAnalysis,
    program: Option<&rils_frontend::ast::Program>,
    text: &str,
    old_name: &str,
    new_name: &str,
) -> RawTextEdit {
    let followed_by_colon = text
        .get(candidate.span.end..)
        .and_then(|rest| rest.trim_start().chars().next())
        == Some(':');
    if !followed_by_colon {
        if candidate.kind == SymbolKind::Field {
            let has_same_span_binding = doc_analysis.symbols.iter().any(|other| {
                other.span == candidate.span
                    && other.is_definition
                    && other.kind == SymbolKind::Variable
            });
            if has_same_span_binding {
                let is_mut = program
                    .and_then(|program| {
                        shorthand_record_pattern_binding_mutability(
                            &program.statements,
                            candidate.span,
                        )
                    })
                    .unwrap_or(false);
                if is_mut && let Some(mut_start) = mut_keyword_start(text, candidate.span.start) {
                    return RawTextEdit {
                        start: mut_start,
                        end: candidate.span.end,
                        new_text: format!("{new_name}: mut {old_name}"),
                    };
                }
                return RawTextEdit {
                    start: candidate.span.start,
                    end: candidate.span.end,
                    new_text: format!("{new_name}: {old_name}"),
                };
            }
        } else if candidate.kind == SymbolKind::Variable && candidate.is_definition {
            let pattern_shorthand = program.and_then(|program| {
                shorthand_record_pattern_binding_mutability(&program.statements, candidate.span)
            });
            let is_shorthand = pattern_shorthand.is_some()
                || doc_analysis
                    .symbols
                    .iter()
                    .any(|other| other.span == candidate.span && other.kind == SymbolKind::Field);
            if is_shorthand {
                if pattern_shorthand == Some(true)
                    && let Some(mut_start) = mut_keyword_start(text, candidate.span.start)
                {
                    return RawTextEdit {
                        start: mut_start,
                        end: candidate.span.end,
                        new_text: format!("{old_name}: mut {new_name}"),
                    };
                }
                return RawTextEdit {
                    start: candidate.span.start,
                    end: candidate.span.end,
                    new_text: format!("{old_name}: {new_name}"),
                };
            }
        }
    }
    RawTextEdit {
        start: candidate.span.start,
        end: candidate.span.end,
        new_text: new_name.to_owned(),
    }
}

fn find_struct_field_owner_span(statements: &[Stmt], field_span: Span) -> Option<Span> {
    for stmt in statements {
        match stmt {
            Stmt::Struct {
                name_span, fields, ..
            } => {
                if fields.iter().any(|field| field.span == field_span) {
                    return Some(*name_span);
                }
            }
            Stmt::Module {
                statements: Some(body),
                ..
            } => {
                if let Some(found) = find_struct_field_owner_span(body, field_span) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_shorthand_field_pattern_edits(
    statements: &[Stmt],
    doc_analysis: &DocumentAnalysis,
    owner_type_id: SymbolId,
    old_name: &str,
    new_name: &str,
    text: &str,
    out: &mut Vec<RawTextEdit>,
) {
    visit_patterns_in_statements(statements, &mut |pattern| {
        if let rils_frontend::ast::Pattern::Record {
            path,
            fields,
            field_spans,
            span,
            ..
        } = pattern
            && let Some((type_name, prefix)) = path.split_last()
        {
            let type_start = span.start
                + prefix
                    .iter()
                    .map(|segment| segment.len() + 2)
                    .sum::<usize>();
            let type_span = Span::in_source(span.source, type_start, type_start + type_name.len());
            let matches_owner = doc_analysis.symbols.iter().any(|sym| {
                sym.span == type_span
                    && (sym.definition_id == Some(owner_type_id)
                        || sym.symbol_id == Some(owner_type_id))
            });
            if matches_owner {
                for ((field_name, subpattern), field_span) in fields.iter().zip(field_spans) {
                    if field_name == old_name
                        && subpattern.span() == *field_span
                        && text.get(field_span.start..field_span.end) == Some(old_name)
                    {
                        let is_mut = matches!(
                            subpattern,
                            rils_frontend::ast::Pattern::Binding { mutable: true, .. }
                        );
                        if is_mut && let Some(mut_start) = mut_keyword_start(text, field_span.start)
                        {
                            out.push(RawTextEdit {
                                start: mut_start,
                                end: field_span.end,
                                new_text: format!("{new_name}: mut {old_name}"),
                            });
                        } else {
                            out.push(RawTextEdit {
                                start: field_span.start,
                                end: field_span.end,
                                new_text: format!("{new_name}: {old_name}"),
                            });
                        }
                    }
                }
            }
        }
    });
}

fn shorthand_record_pattern_binding_mutability(
    statements: &[Stmt],
    target_span: Span,
) -> Option<bool> {
    let mut found = None;
    visit_patterns_in_statements(statements, &mut |pattern| {
        if let rils_frontend::ast::Pattern::Record {
            fields,
            field_spans,
            ..
        } = pattern
        {
            for ((_, subpattern), field_span) in fields.iter().zip(field_spans) {
                if *field_span == target_span && subpattern.span() == *field_span {
                    found = Some(matches!(
                        subpattern,
                        rils_frontend::ast::Pattern::Binding { mutable: true, .. }
                    ));
                }
            }
        }
    });
    found
}

fn visit_patterns_in_statements(
    statements: &[Stmt],
    visitor: &mut impl FnMut(&rils_frontend::ast::Pattern),
) {
    for stmt in statements {
        match stmt {
            Stmt::Function { body, .. } => visit_patterns_in_block(body, visitor),
            Stmt::Impl { methods, .. } => {
                for method in methods {
                    visit_patterns_in_block(&method.body, visitor);
                }
            }
            Stmt::Trait { methods, .. } => {
                for method in methods {
                    if let Some(body) = &method.body {
                        visit_patterns_in_block(body, visitor);
                    }
                }
            }
            Stmt::Module {
                statements: Some(body),
                ..
            } => visit_patterns_in_statements(body, visitor),
            Stmt::Let {
                pattern,
                initializer,
                else_branch,
                ..
            } => {
                visit_patterns_in_pattern(pattern, visitor);
                visit_patterns_in_expr(initializer, visitor);
                if let Some(else_branch) = else_branch {
                    visit_patterns_in_block(else_branch, visitor);
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                visit_patterns_in_expr(condition, visitor);
                visit_patterns_in_block(body, visitor);
            }
            Stmt::WhileLet {
                pattern,
                value,
                body,
                ..
            } => {
                visit_patterns_in_pattern(pattern, visitor);
                visit_patterns_in_expr(value, visitor);
                visit_patterns_in_block(body, visitor);
            }
            Stmt::Loop { body, .. } => visit_patterns_in_block(body, visitor),
            Stmt::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                visit_patterns_in_pattern(pattern, visitor);
                visit_patterns_in_expr(iterable, visitor);
                visit_patterns_in_block(body, visitor);
            }
            Stmt::Return {
                value: Some(expr), ..
            }
            | Stmt::Break {
                value: Some(expr), ..
            }
            | Stmt::Expr {
                expression: expr, ..
            } => visit_patterns_in_expr(expr, visitor),
            _ => {}
        }
    }
}

fn visit_patterns_in_block(
    block: &rils_frontend::ast::Block,
    visitor: &mut impl FnMut(&rils_frontend::ast::Pattern),
) {
    visit_patterns_in_statements(&block.statements, visitor);
}

fn visit_patterns_in_pattern(
    pattern: &rils_frontend::ast::Pattern,
    visitor: &mut impl FnMut(&rils_frontend::ast::Pattern),
) {
    visitor(pattern);
    match pattern {
        rils_frontend::ast::Pattern::At { pattern, .. } => {
            visit_patterns_in_pattern(pattern, visitor);
        }
        rils_frontend::ast::Pattern::Or { patterns, .. } => {
            for alt in patterns {
                visit_patterns_in_pattern(alt, visitor);
            }
        }
        rils_frontend::ast::Pattern::Tuple { elements, .. }
        | rils_frontend::ast::Pattern::Array { elements, .. } => {
            for element in elements {
                visit_patterns_in_pattern(element, visitor);
            }
        }
        rils_frontend::ast::Pattern::TupleVariant { fields, .. } => {
            for field in fields {
                visit_patterns_in_pattern(field, visitor);
            }
        }
        rils_frontend::ast::Pattern::Record { fields, .. } => {
            for (_, field) in fields {
                visit_patterns_in_pattern(field, visitor);
            }
        }
        _ => {}
    }
}

fn visit_patterns_in_expr(
    expr: &rils_frontend::ast::Expr,
    visitor: &mut impl FnMut(&rils_frontend::ast::Pattern),
) {
    use rils_frontend::ast::Expr;
    match expr {
        Expr::Block(block) => visit_patterns_in_block(block, visitor),
        Expr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            visit_patterns_in_expr(condition, visitor);
            visit_patterns_in_block(then_branch, visitor);
            if let Some(else_branch) = else_branch {
                visit_patterns_in_expr(else_branch, visitor);
            }
        }
        Expr::IfLet {
            pattern,
            value,
            then_branch,
            else_branch,
            ..
        } => {
            visit_patterns_in_pattern(pattern, visitor);
            visit_patterns_in_expr(value, visitor);
            visit_patterns_in_block(then_branch, visitor);
            if let Some(else_branch) = else_branch {
                visit_patterns_in_expr(else_branch, visitor);
            }
        }
        Expr::Match { value, arms, .. } => {
            visit_patterns_in_expr(value, visitor);
            for arm in arms {
                visit_patterns_in_pattern(&arm.pattern, visitor);
                if let Some(guard) = &arm.guard {
                    visit_patterns_in_expr(guard, visitor);
                }
                visit_patterns_in_expr(&arm.expression, visitor);
            }
        }
        Expr::Call {
            callee, arguments, ..
        } => {
            visit_patterns_in_expr(callee, visitor);
            for arg in arguments {
                visit_patterns_in_expr(arg, visitor);
            }
        }
        Expr::Binary { left, right, .. }
        | Expr::Logical { left, right, .. }
        | Expr::Range {
            start: left,
            end: right,
            ..
        } => {
            visit_patterns_in_expr(left, visitor);
            visit_patterns_in_expr(right, visitor);
        }
        Expr::Unary { operand, .. }
        | Expr::Borrow {
            target: operand, ..
        }
        | Expr::Cast { operand, .. }
        | Expr::Try { operand, .. } => visit_patterns_in_expr(operand, visitor),
        Expr::Assign { target, value, .. } => {
            visit_patterns_in_expr(target, visitor);
            visit_patterns_in_expr(value, visitor);
        }
        Expr::Member { object, .. } => visit_patterns_in_expr(object, visitor),
        Expr::Index { object, index, .. } => {
            visit_patterns_in_expr(object, visitor);
            visit_patterns_in_expr(index, visitor);
        }
        Expr::Tuple { elements, .. } => {
            for elem in elements {
                visit_patterns_in_expr(elem, visitor);
            }
        }
        Expr::Array {
            elements, repeat, ..
        } => {
            for elem in elements {
                visit_patterns_in_expr(elem, visitor);
            }
            if let Some(repeat) = repeat {
                visit_patterns_in_expr(repeat, visitor);
            }
        }
        Expr::RecordLiteral { fields, .. } => {
            for field in fields {
                visit_patterns_in_expr(&field.value, visitor);
            }
        }
        _ => {}
    }
}
