use super::*;

impl Server {
    pub(super) fn definition(
        &self,
        params: &Value,
        builtin_documents: bool,
    ) -> Result<Value, AnyError> {
        let (uri, document, offset) = self.document_and_offset(params)?;
        if matches!(
            identifier_at(&document.text, offset),
            Some("crate" | "super")
        ) {
            return Ok(Value::Null);
        }
        if let Some((_, target_uri)) = document
            .editor
            .mod_targets
            .iter()
            .find(|(span, _)| span.start <= offset && offset <= span.end)
        {
            return Ok(json!({
                "uri": target_uri,
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 0 }
                }
            }));
        }
        let current_symbol = self.editor_analysis(document).and_then(|view| {
            view.symbols
                .iter()
                .find(|symbol| symbol.span.start <= offset && offset <= symbol.span.end)
        });
        if current_symbol.is_none()
            && let Some(location) = self.qualified_module_definition(document, offset, false)
        {
            return Ok(location);
        }
        if current_symbol.is_some_and(|symbol| symbol.kind == SymbolKind::Module)
            && let Some(location) = self.qualified_module_definition(document, offset, true)
        {
            return Ok(location);
        }
        if builtin_documents
            && current_symbol.is_none()
            && let Some((decl, _)) = self.qualified_builtin_owner(document, offset)
        {
            return Ok(builtin_documents::location(decl.path).unwrap_or(Value::Null));
        }
        if builtin_documents
            && let Some(symbol) = current_symbol
            && matches!(symbol.kind, SymbolKind::Type | SymbolKind::Trait)
            && symbol.definition_span.is_none()
        {
            let path = host_path_at(self, document, offset);
            if !path.as_deref().is_some_and(|p| {
                self.host_for_source(document.source_id)
                    .host_type(p)
                    .is_some()
            }) && let Some(decl) = builtin_documents::type_declaration(symbol, path.as_deref())
            {
                return Ok(builtin_documents::location(decl.path).unwrap_or(Value::Null));
            }
        }
        let Some(current_analysis) = analysis(document) else {
            // An inlay hint can still target an intact declaration in the current edit.
            if let Some(symbol) = self.recovered_document(document).and_then(|view| {
                view.analysis.symbols.iter().find(|symbol| {
                    symbol.is_definition
                        && symbol.definition_span == Some(symbol.span)
                        && matches!(symbol.kind, SymbolKind::Type | SymbolKind::Trait)
                        && symbol.span.start <= offset
                        && offset < symbol.span.end
                })
            }) {
                return Ok(json!({"uri": uri, "range": range(&document.text, symbol.span)}));
            }
            return Ok(self
                .project_definition(&uri, document, offset)
                .unwrap_or(Value::Null));
        };
        let Some(symbol) = current_symbol else {
            return Ok(self
                .project_definition(&uri, document, offset)
                .unwrap_or(Value::Null));
        };
        if let Some(method) = current_analysis.selected_method(symbol.span) {
            let target = method.definition.and_then(|span| {
                let uri = self.document_uri_for_source(span.source)?;
                let target = self.documents.get(uri)?;
                target
                    .analysis
                    .is_ok()
                    .then(|| json!({ "uri": uri, "range": range(&target.text, span) }))
            });
            return Ok(target.unwrap_or(Value::Null));
        }
        if let Some(definition) = self.project_definition(&uri, document, offset) {
            return Ok(definition);
        }
        let target_id = symbol.definition_id.or(symbol.symbol_id);
        if let Some(target_id) = target_id {
            if let Some(definition) = self.project_definition_by_id(target_id)
                && let Some(target_uri) = self.document_uri_for_source(definition.span.source)
                && let Some(target_document) = self.documents.get(target_uri)
            {
                if target_document.analysis.is_err() {
                    return Ok(Value::Null);
                }
                return Ok(json!({
                    "uri": target_uri,
                    "range": range(&target_document.text, definition.span)
                }));
            }
            for (candidate_uri, candidate_document) in &self.documents {
                let Some(candidate_analysis) = analysis(candidate_document) else {
                    continue;
                };
                if let Some(definition) = candidate_analysis.def_map.definition(target_id) {
                    return Ok(json!({
                        "uri": candidate_uri,
                        "range": range(&candidate_document.text, definition.span)
                    }));
                }
            }
        }
        Ok(Value::Null)
    }

    fn project_definition(&self, uri: &str, document: &Document, offset: usize) -> Option<Value> {
        if let Some(symbol) = analysis(document).and_then(|current| {
            current
                .symbols
                .iter()
                .find(|symbol| symbol.span.start <= offset && offset <= symbol.span.end)
        }) {
            if let Some(definition_span) = symbol
                .definition_span
                .filter(|span| span.source != document.source_id)
            {
                if let Some((target_uri, target_document)) = self
                    .documents
                    .iter()
                    .find(|(_, candidate)| candidate.source_id == definition_span.source)
                {
                    if target_document.analysis.is_err() {
                        return Some(Value::Null);
                    }
                    return Some(json!({
                        "uri": target_uri,
                        "range": range(&target_document.text, definition_span)
                    }));
                }
            }
        }
        let (target_uri, member) = self.project_member_target(uri, document, offset)?;
        let owned_source;
        let source = if let Some(document) = self.documents.get(&target_uri) {
            document.text.as_str()
        } else {
            owned_source = fs::read_to_string(file_uri_to_path(&target_uri)?).ok()?;
            &owned_source
        };
        let program = parse(lex(source).ok()?).ok()?;
        let span = program.statements.iter().find_map(|statement| {
            if !statement
                .visibility()
                .is_some_and(|visibility| visibility.is_public())
            {
                return None;
            }
            declaration_name_span(statement, &member)
        })?;
        Some(json!({
            "uri": target_uri,
            "range": range(source, span)
        }))
    }

    pub(super) fn references(&self, params: &Value) -> Result<Value, AnyError> {
        let (uri, document, offset) = self.document_and_offset(params)?;
        if matches!(
            identifier_at(&document.text, offset),
            Some("crate" | "super")
        ) {
            return Ok(json!([]));
        }
        let Some(current_analysis) = analysis(document) else {
            return Ok(json!([]));
        };
        let Some(symbol) = current_analysis
            .symbols
            .iter()
            .find(|symbol| symbol.span.start <= offset && offset <= symbol.span.end)
        else {
            return Ok(json!([]));
        };
        let include_declaration = params
            .pointer("/context/includeDeclaration")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let target_id = if symbol.is_definition {
            symbol.definition_id.or(symbol.symbol_id)
        } else {
            self.project_symbol_id(&uri, document, offset, symbol.kind)
                .or(symbol.definition_id)
        };
        let external = symbol.external_function.as_ref();
        if target_id.is_none() && external.is_none() {
            return Ok(json!([]));
        }
        let project = self
            .project_for_source(document.source_id)
            .map(Project::root);
        let mut locations = self
            .documents
            .iter()
            .flat_map(|(candidate_uri, candidate_document)| {
                analysis(candidate_document)
                    .into_iter()
                    .flat_map(|analysis| analysis.symbols.iter())
                    .filter(|candidate| {
                        (if let Some(external) = external {
                            candidate.external_function.as_ref() == Some(external)
                                && (candidate_document.source_id == document.source_id
                                    || project.is_some()
                                        && self
                                            .project_for_source(candidate_document.source_id)
                                            .map(Project::root)
                                            == project)
                        } else {
                            candidate.symbol_id == target_id || candidate.definition_id == target_id
                        }) && (include_declaration || !candidate.is_definition)
                    })
                    .map(|candidate| {
                        json!({
                            "uri": candidate_uri,
                            "range": range(&candidate_document.text, candidate.span)
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        locations.sort_by_cached_key(|location| {
            (
                location["uri"].as_str().unwrap_or_default().to_owned(),
                location["range"]["start"]["line"].as_u64(),
                location["range"]["start"]["character"].as_u64(),
                location["range"]["end"]["line"].as_u64(),
                location["range"]["end"]["character"].as_u64(),
            )
        });
        locations.dedup();
        Ok(json!(locations))
    }

    pub(super) fn project_symbol_id(
        &self,
        uri: &str,
        document: &Document,
        offset: usize,
        expected_kind: SymbolKind,
    ) -> Option<rils_frontend::SymbolId> {
        if let Some(symbol) = analysis(document).and_then(|current| {
            current
                .symbols
                .iter()
                .find(|symbol| symbol.span.start <= offset && offset <= symbol.span.end)
        }) {
            if let Some(definition_span) = symbol
                .definition_span
                .filter(|span| span.source != document.source_id)
            {
                if let Some(target_document) = self
                    .documents
                    .values()
                    .find(|candidate| candidate.source_id == definition_span.source)
                {
                    if let Some(target_analysis) = analysis(target_document) {
                        if let Some(definition) = target_analysis
                            .def_map
                            .definition_at(definition_span)
                            .filter(|definition| {
                                definition.name == symbol.name
                                    && compatible_symbol_kinds(definition.kind, expected_kind)
                            })
                        {
                            return Some(definition.id);
                        }
                    }
                }
            }
        }
        let (target_uri, member) = self.project_member_target(uri, document, offset)?;
        let target_document = self.documents.get(&target_uri)?;
        let program = self.parsed_document(target_document)?;
        let public_span = program.statements.iter().find_map(|statement| {
            if !statement
                .visibility()
                .is_some_and(|visibility| visibility.is_public())
            {
                return None;
            }
            declaration_name_span(statement, &member)
        })?;
        let definition = analysis(target_document)?
            .def_map
            .definition_at(public_span)
            .filter(|definition| {
                definition.name == member && compatible_symbol_kinds(definition.kind, expected_kind)
            })?;
        Some(definition.id)
    }

    fn project_member_target(
        &self,
        _uri: &str,
        document: &Document,
        offset: usize,
    ) -> Option<(String, String)> {
        let project = self.project_for_source(document.source_id)?;
        let qualified = qualified_path_through_identifier_at(&document.text, offset)
            .map(|qualified| resolve_path_alias_at(&document.text, &qualified, offset))
            .or_else(|| imported_path_at(self, document, offset))
            .or_else(|| {
                // A project index can resolve an explicit import even when this buffer
                // was last checked independently of its dependencies.
                let name = identifier_at(&document.text, offset)?;
                let program = self.parsed_document(document)?;
                let mut paths = program
                    .statements
                    .iter()
                    .filter_map(|statement| {
                        if let Stmt::Use { imports, .. } = statement {
                            Some(imports)
                        } else {
                            None
                        }
                    })
                    .flatten()
                    .filter(|import| import.binding_name() == Some(name))
                    .map(|import| import.path.join("::"));
                let path = paths.next()?;
                paths.all(|other| other == path).then_some(path)
            })?;
        let (qualifier, member) = qualified.rsplit_once("::")?;
        let index = self.project_semantics(project)?;
        let module = index.resolve(document.source_id, qualifier)?;
        let target_uri = self.document_uri_for_source(module.source?)?.to_owned();
        Some((target_uri, member.to_owned()))
    }

    pub(super) fn hover(&self, params: &Value) -> Result<Value, AnyError> {
        let (_uri, document, offset) = self.document_and_offset(params)?;
        let Some(analysis) = self.editor_analysis(document) else {
            return Ok(Value::Null);
        };
        let symbol = analysis
            .symbols
            .iter()
            .find(|symbol| symbol.span.start <= offset && offset <= symbol.span.end);
        if symbol.is_none()
            && let Some(error) =
                analysis.error_covering(Span::in_source(document.source_id, offset, offset))
        {
            return Ok(
                json!({"contents":{"kind":"plaintext","value":error.message}, "range":range(&document.text, error.span)}),
            );
        }
        if symbol.is_none()
            && let Some(detail) = self.host_symbol_detail(document, offset)
        {
            return Ok(json!({
                "contents": hover_contents(self.host_type_hover_path(document, offset), &detail, "")
            }));
        }
        let Some(symbol) = symbol else {
            if let Some((decl, span)) = self.qualified_builtin_owner(document, offset) {
                return Ok(
                    json!({"contents": builtin_documents::hover(decl), "range": range(&document.text, span)}),
                );
            }
            if let Some((contents, span)) = self.qualified_module_hover(document, offset, false) {
                return Ok(json!({"contents": contents, "range": range(&document.text, span)}));
            }
            return Ok(Value::Null);
        };
        if let Some(crate_name) = self.dependency_crate_hover_name(document.source_id, symbol) {
            return Ok(json!({
                "contents": hover_contents(None, &crate_name, ""),
                "range": range(&document.text, symbol.span)
            }));
        }
        if symbol.kind == SymbolKind::Module
            && symbol.definition_span.is_none()
            && let Some((contents, span)) = self.qualified_module_hover(document, offset, true)
        {
            return Ok(json!({"contents": contents, "range": range(&document.text, span)}));
        }
        if let Some(method) = analysis.method_hover(symbol.span) {
            return Ok(json!({
                "contents": hover_contents(Some(method.owner.clone()), &method.detail, method.documentation),
                "range": range(&document.text, symbol.span)
            }));
        }
        if (symbol.kind == SymbolKind::Method
            || symbol.detail.is_none() && symbol.definition_span.is_none())
            && let Some(error) = analysis.error_covering(symbol.span)
        {
            return Ok(json!({
                "contents": {"kind":"plaintext", "value": error.message},
                "range": range(&document.text, symbol.span)
            }));
        }
        let manifest_path = host_path_at(self, document, offset);
        let is_explicit_manifest_symbol = manifest_path.as_deref().is_some_and(|path| {
            self.host_for_source(document.source_id)
                .host_type(path)
                .is_some()
                || path.rsplit_once("::").is_some_and(|(owner, variant)| {
                    self.host_for_source(document.source_id)
                        .host_type(owner)
                        .and_then(|declaration| declaration.enum_definition.as_ref())
                        .is_some_and(|definition| definition.variants.contains_key(variant))
                })
        });
        let host_detail = (symbol.kind != SymbolKind::Trait
            && (is_explicit_manifest_symbol
                || (!symbol.is_definition
                    && (symbol
                        .detail
                        .as_deref()
                        .is_some_and(|detail| detail.starts_with("host "))
                        || (symbol.definition_span.is_none()
                            && symbol.symbol_id.is_none()
                            && symbol.definition_id.is_none())))))
        .then(|| self.host_symbol_detail(document, offset))
        .flatten();
        let is_host_symbol = host_detail.is_some();
        let declaration = if symbol.definition_span.is_none() && !is_host_symbol {
            match symbol.kind {
                SymbolKind::Type | SymbolKind::Trait => {
                    builtin_documents::type_declaration(symbol, manifest_path.as_deref())
                }
                SymbolKind::Macro => rils_builtins::macro_declaration(&symbol.name),
                _ => None,
            }
        } else {
            None
        };
        let detail = if symbol.kind == SymbolKind::Trait
            && let Some(declaration) = declaration
        {
            rils_frontend::semantic::DeclarationTypeResolver::builtin_trait_detail(declaration.path)
                .unwrap_or_else(|| format!("trait {}", declaration.path))
        } else if let Some(host_detail) = host_detail {
            host_detail
        } else if symbol.kind == SymbolKind::Macro {
            format!("macro {}!", symbol.name)
        } else if let Some(declaration) = declaration {
            let name = &symbol.name;
            if declaration.type_parameters.is_empty() {
                name.clone()
            } else {
                format!("{name}<{}>", declaration.type_parameters.join(", "))
            }
        } else {
            match (&symbol.detail, &symbol.inferred_type) {
                (Some(detail), _) => detail.clone(),
                (_, Some(inferred)) if symbol.kind == SymbolKind::Field => {
                    rils_frontend::analysis::field_detail(&symbol.name, inferred)
                }
                _ if symbol.kind == SymbolKind::Field => return Ok(Value::Null),
                (_, Some(inferred))
                    if matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method) =>
                {
                    function_declaration(&symbol.name, inferred)
                }
                (_, Some(inferred)) if symbol.kind == SymbolKind::Parameter => {
                    format!("{}: {inferred}", symbol.name)
                }
                (_, Some(inferred)) if symbol.kind == SymbolKind::Variable => {
                    format!("let {}: {inferred}", symbol.name)
                }
                _ if matches!(
                    symbol.kind,
                    SymbolKind::Method
                        | SymbolKind::Function
                        | SymbolKind::Parameter
                        | SymbolKind::Variable
                ) =>
                {
                    return Ok(Value::Null);
                }
                _ => format!("{} {}", kind_label(symbol.kind), symbol.name),
            }
        };
        let context = if is_host_symbol {
            self.host_type_hover_path(document, offset)
        } else {
            self.hover_path(document.source_id, symbol)
        };
        let source_docs;
        let documentation = if let Some(item) = declaration {
            item.documentation.trim()
        } else if symbol.is_definition
            && symbol.definition_span == Some(symbol.span)
            && matches!(symbol.kind, SymbolKind::Type | SymbolKind::Trait)
        {
            source_docs = declaration_docs(&document.text, symbol.span);
            &source_docs
        } else {
            ""
        };
        Ok(json!({
            "contents": hover_contents(context, &detail, documentation),
            "range": range(&document.text, symbol.span)
        }))
    }

    /// Host manifest references do not have a source span to point at, but
    /// they should still provide the same useful declaration text as native
    /// symbols. Resolve an unannotated type occurrence against the manifest
    /// and keep overload information for functions.
    fn host_symbol_detail(&self, document: &Document, offset: usize) -> Option<String> {
        let resolved = host_path_at(self, document, offset);
        if let Some(resolved) = resolved.as_deref()
            && let Some((owner, variant)) = resolved.rsplit_once("::")
            && let Some(declaration) = self.host_for_source(document.source_id).host_type(owner)
            && let Some(enum_definition) = &declaration.enum_definition
            && let Some(raw) = enum_definition.variants.get(variant)
        {
            let owner = owner.rsplit("::").next().unwrap_or(owner);
            return Some(format!("variant {owner}::{variant} = 0x{raw:x}"));
        }
        let resolved = resolved?;
        if let Some(declaration) = self
            .host_for_source(document.source_id)
            .host_type(&resolved)
        {
            return Some(host_type_detail(declaration));
        }
        let functions = self
            .host_for_source(document.source_id)
            .functions()
            .filter(|function| function.name == resolved)
            .collect::<Vec<_>>();
        if functions.is_empty() {
            return None;
        }
        let mut declarations = functions
            .iter()
            .map(|function| host_function_detail(&function.name, function))
            .collect::<Vec<_>>();
        declarations.sort();
        declarations.dedup();
        Some(declarations.join("\n"))
    }

    fn host_type_hover_path(&self, document: &Document, offset: usize) -> Option<String> {
        let resolved = host_path_at(self, document, offset)?;
        if self
            .host_for_source(document.source_id)
            .host_type(&resolved)
            .is_some()
        {
            return resolved
                .rsplit_once("::")
                .map(|(module, _)| module.to_owned());
        }
        let (owner, variant) = resolved.rsplit_once("::")?;
        self.host_for_source(document.source_id)
            .host_type(owner)
            .and_then(|declaration| declaration.enum_definition.as_ref())
            .filter(|definition| definition.variants.contains_key(variant))
            .map(|_| owner.to_owned())
    }

    fn dependency_crate_hover_name(
        &self,
        current_source: SourceId,
        symbol: &SymbolOccurrence,
    ) -> Option<String> {
        if symbol.kind != SymbolKind::Module {
            return None;
        }
        let project = self.project_for_source(current_source)?;
        let index = self.project_semantics(project)?;
        let candidate = symbol
            .detail
            .as_deref()
            .and_then(|detail| detail.strip_prefix("module "))
            .unwrap_or(symbol.name.as_str());
        (!candidate.contains("::") && index.module_graph().is_dependency_package(candidate))
            .then(|| candidate.to_owned())
    }

    fn hover_path(&self, current_source: SourceId, symbol: &SymbolOccurrence) -> Option<String> {
        let definition_source = symbol
            .definition_span
            .map(|span| span.source)
            .unwrap_or(current_source);
        let project = self
            .project_for_source(current_source)
            .or_else(|| self.project_for_source(definition_source));
        let Some(project) = project else {
            return match &symbol.container {
                Some(SymbolContainer::Module(module)) => Some(module.clone()),
                Some(SymbolContainer::Type(owner)) => Some(owner.clone()),
                None => None,
            };
        };
        let index = self.project_semantics(project);
        let module_data = index.and_then(|index| index.module(definition_source));
        let module_path = module_data.map(|module| module.path.as_str()).unwrap_or("");
        let package_name = index
            .zip(module_data)
            .and_then(|(index, module)| index.module_graph().package_name(module.id));
        let is_dependency_prefix = |path: &str| {
            index.is_some_and(|index| {
                path.split("::")
                    .next()
                    .is_some_and(|first| index.module_graph().is_dependency_package(first))
            })
        };
        match &symbol.container {
            Some(SymbolContainer::Module(module)) => {
                if module.is_empty() || module == "crate" {
                    Some(package_name.unwrap_or("crate").to_owned())
                } else if let Some(pkg) = package_name {
                    if module == pkg || module.starts_with(&format!("{pkg}::")) {
                        Some(module.clone())
                    } else {
                        Some(format!("{pkg}::{module}"))
                    }
                } else if is_dependency_prefix(module) {
                    Some(module.clone())
                } else {
                    Some(format!("crate::{module}"))
                }
            }
            Some(SymbolContainer::Type(owner)) => {
                if module_path.is_empty() {
                    Some(format!("crate::{owner}"))
                } else if package_name.is_some() || is_dependency_prefix(module_path) {
                    Some(format!("{module_path}::{owner}"))
                } else {
                    Some(format!("crate::{module_path}::{owner}"))
                }
            }
            None => None,
        }
    }
}

pub(super) fn host_type_detail(declaration: &rils_host::HostTypeDeclaration) -> String {
    let type_name = declaration
        .name
        .rsplit("::")
        .next()
        .unwrap_or(&declaration.name);
    if let Some(enum_definition) = &declaration.enum_definition {
        let flags = if enum_definition.flags {
            ", implements BitFlags"
        } else {
            ""
        };
        let variants = enum_definition
            .variants
            .keys()
            .map(|variant| format!("    {variant},"))
            .collect::<Vec<_>>()
            .join("\n");
        return format!(
            "// host enum: {}{flags}\nenum {} {{\n{variants}\n}}",
            enum_definition.underlying_type, type_name
        );
    }
    // HostHandle values are opaque in Rils even when their managed
    // implementation inherits UnityEngine.Object. Keep the hover in
    // Rils terms and hide the managed class hierarchy.
    format!("struct {type_name}")
}

fn declaration_docs(text: &str, span: Span) -> String {
    let Some((before, prefix)) = text[..span.start].rsplit_once('\n') else {
        return String::new();
    };
    // A preceding doc comment belongs to the item starting this line, never an
    // inline declaration or a generic parameter inside that item.
    if !matches!(
        prefix.split_whitespace().last(),
        Some("struct" | "enum" | "trait" | "type")
    ) || prefix.contains(['{', '}', ';'])
    {
        return String::new();
    }
    let mut lines: Vec<_> = before
        .lines()
        .rev()
        .skip_while(|line| line.trim().starts_with("#[") && line.trim().ends_with(']'))
        .map_while(|line| line.trim_start().strip_prefix("///"))
        .map(|doc| doc.strip_prefix(' ').unwrap_or(doc))
        .collect();
    lines.reverse();
    lines.join("\n")
}

pub(super) fn hover_contents(
    context: Option<String>,
    declaration: &str,
    documentation: &str,
) -> Value {
    let mut blocks = Vec::new();
    if let Some(context) = context {
        blocks.push(format!("```rils\n{context}\n```"));
    }
    blocks.push(format!("```rils\n{declaration}\n```"));
    if !documentation.is_empty() {
        blocks.push(documentation.to_owned());
    }
    json!({ "kind": "markdown", "value": blocks.join("\n\n") })
}

fn imported_path_at(server: &Server, document: &Document, offset: usize) -> Option<String> {
    let identifier = identifier_at(&document.text, offset)?;
    server
        .editor_analysis(document)?
        .visible_names(document.source_id, offset)
        .into_iter()
        .find(|binding| binding.name == identifier)?
        .canonical_path
}

fn host_path_at(server: &Server, document: &Document, offset: usize) -> Option<String> {
    let Some(path) = qualified_path_through_identifier_at(&document.text, offset) else {
        return imported_path_at(server, document, offset);
    };
    let (root, suffix) = path.split_once("::")?;
    let resolved = server
        .editor_analysis(document)?
        .visible_names(document.source_id, offset)
        .into_iter()
        .find(|binding| binding.name == root);
    match resolved {
        Some(binding) if binding.canonical_path.is_some() => {
            Some(format!("{}::{suffix}", binding.canonical_path?))
        }
        Some(binding)
            if binding.kind != SymbolKind::Module || binding.definition_span.is_some() =>
        {
            None
        }
        _ => Some(path),
    }
}

/// Return only the qualified path through the identifier under the cursor.
/// For `CameraType::Game`, hovering `CameraType` must not include `::Game`,
/// while hovering `Game` must see the complete variant path.
fn qualified_path_through_identifier_at(text: &str, offset: usize) -> Option<String> {
    let offset = floor_char_boundary(text, offset.min(text.len()));
    let path_character =
        |character: char| character == ':' || character == '_' || character.is_alphanumeric();
    let identifier_character = |character: char| character == '_' || character.is_alphanumeric();
    let mut start = offset;
    for (index, character) in text[..offset].char_indices().rev() {
        if !path_character(character) {
            break;
        }
        start = index;
    }
    let mut end = offset;
    for (relative, character) in text[offset..].char_indices() {
        if !identifier_character(character) {
            break;
        }
        end = offset + relative + character.len_utf8();
    }
    let path = text[start..end].trim_matches(':');
    path.contains("::").then(|| path.to_owned())
}

fn identifier_at(text: &str, offset: usize) -> Option<&str> {
    let offset = floor_char_boundary(text, offset.min(text.len()));
    let allowed = |character: char| character == '_' || character.is_alphanumeric();
    let mut start = offset;
    for (index, character) in text[..offset].char_indices().rev() {
        if !allowed(character) {
            break;
        }
        start = index;
    }
    let mut end = offset;
    for (relative, character) in text[offset..].char_indices() {
        if !allowed(character) {
            break;
        }
        end = offset + relative + character.len_utf8();
    }
    (start < end).then(|| &text[start..end])
}
