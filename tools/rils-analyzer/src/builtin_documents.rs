//! Read-only editor documents for declarations compiled into the standard library.
use super::*;
use rils_builtins::{BuiltinDeclaration, BuiltinKind};
use rils_frontend::token::TokenKind;
use std::{
    borrow::Cow,
    sync::{LazyLock, OnceLock},
};

struct BuiltinDocument {
    uri: String,
    text: Cow<'static, str>,
    name: Span,
}

/// Map a resolved source occurrence to the same catalog entry used by its hint.
pub(super) fn type_declaration(
    symbol: &SymbolOccurrence,
    path: Option<&str>,
) -> Option<&'static BuiltinDeclaration> {
    use rils_frontend::standard_library::{
        builtin_trait_name, builtin_type_arguments, builtin_type_name,
    };
    if symbol.definition_span.is_some() || symbol.definition_id.is_some() {
        return None;
    }
    let name = path.unwrap_or(&symbol.name);
    let canonical = match symbol.kind {
        SymbolKind::Type => builtin_type_name(name).or_else(|| {
            symbol
                .inferred_type
                .as_ref()
                .and_then(builtin_type_arguments)
                .map(|(d, _)| d.path)
        }),
        SymbolKind::Trait => builtin_trait_name(name).or_else(|| match &symbol.inferred_type {
            Some(Type::Named { name, .. }) => builtin_trait_name(name),
            _ => None,
        }),
        _ => None,
    }?;
    rils_builtins::builtin(canonical)
}

pub(super) fn hover(decl: &BuiltinDeclaration) -> Value {
    let detail = if decl.kind == BuiltinKind::Trait {
        DeclarationTypeResolver::builtin_trait_detail(decl.path)
            .unwrap_or_else(|| format!("trait {}", decl.path))
    } else {
        signature(decl)
    };
    super::navigation::hover_contents(
        decl.declaring_module().map(str::to_owned),
        &detail,
        decl.documentation.trim(),
    )
}

fn signature(declaration: &BuiltinDeclaration) -> String {
    let name = declaration.path.rsplit("::").next().unwrap();
    if declaration.type_parameters.is_empty() {
        name.to_owned()
    } else {
        format!("{name}<{}>", declaration.type_parameters.join(", "))
    }
}

impl Server {
    /// Qualified expressions record their member occurrence separately from
    /// the owner. Resolve the owner's real token through the module exports.
    pub(super) fn qualified_builtin_owner(
        &self,
        doc: &Document,
        offset: usize,
    ) -> Option<(&'static BuiltinDeclaration, Span)> {
        use TokenKind as K;
        let tokens = doc.tokens()?;
        let index = tokens.partition_point(|t| t.span.end <= offset);
        let token = tokens.get(index)?;
        if token.span.start > offset
            || !matches!(token.kind, K::Identifier(_))
            || tokens.get(index + 1)?.kind != K::ColonColon
        {
            return None;
        }
        let mut start = index;
        while start >= 2
            && tokens[start - 1].kind == K::ColonColon
            && matches!(
                tokens[start - 2].kind,
                K::Identifier(_) | K::Crate | K::Super
            )
        {
            start -= 2;
        }
        if start == index {
            return None;
        }
        let segments: Vec<_> = tokens[start..=index]
            .iter()
            .step_by(2)
            .map(|t| text_at(&doc.text, t.span).to_owned())
            .collect();
        let declarations = self.completion_declarations(doc)?;
        let file_module = self.document_module(doc.source_id);
        let module = self
            .editor_analysis(doc)?
            .lexical_module(doc.source_id, offset)
            .unwrap_or(&file_module);
        let export = rils_frontend::exports::resolve_export(
            declarations.module_exports(),
            module,
            &segments,
        )?;
        if export.span.is_some() || !matches!(export.kind, SymbolKind::Type | SymbolKind::Trait) {
            return None;
        }
        let declaration = rils_builtins::builtin(&export.canonical_path)?;
        Some((declaration, token.span))
    }

    /// Resolve a module segment in a qualified path or `use` import (for example
    /// `fs` in `std::fs::read_to_string`, `use std::fs;`, or aliased `fs::read_to_string`).
    pub(super) fn qualified_module_hover(
        &self,
        doc: &Document,
        offset: usize,
        allow_standalone: bool,
    ) -> Option<(Value, Span)> {
        let (resolved, span) = qualified_module_path_at(doc, offset, allow_standalone)?;

        if !rils_builtins::builtin_module_members(&resolved).is_empty()
            || rils_builtins::builtin_module_documentation(&resolved).is_some()
        {
            let context = resolved
                .rsplit_once("::")
                .map(|(parent, _)| parent.to_owned());
            let name = resolved.rsplit("::").next().unwrap_or(&resolved);
            let doc_text = rils_builtins::builtin_module_documentation(&resolved).unwrap_or("");
            return Some((
                super::navigation::hover_contents(context, &format!("mod {name}"), doc_text),
                span,
            ));
        }

        let host = self.host_for_source(doc.source_id);
        let host_prefix = format!("{resolved}::");
        let is_host_module = host
            .modules()
            .any(|m| m.name == resolved || m.name.starts_with(&host_prefix))
            || host.types().any(|t| t.name.starts_with(&host_prefix))
            || host.functions().any(|f| f.name.starts_with(&host_prefix));
        if is_host_module {
            let context = resolved
                .rsplit_once("::")
                .map(|(parent, _)| parent.to_owned());
            let name = resolved.rsplit("::").next().unwrap_or(&resolved);
            return Some((
                super::navigation::hover_contents(context, &format!("mod {name}"), ""),
                span,
            ));
        }

        let export = self.resolve_qualified_module_export(doc, offset, &resolved)?;
        let is_dependency_root = export.module_path.is_empty()
            && self
                .project_for_source(doc.source_id)
                .and_then(|project| self.project_semantics(project))
                .is_some_and(|index| index.module_graph().is_dependency_package(&export.name));
        if is_dependency_root {
            let crate_doc = self
                .dependency_crate_doc(doc.source_id, &export.name)
                .unwrap_or_default();
            return Some((
                super::navigation::hover_contents(None, &export.name, &crate_doc),
                span,
            ));
        }
        let context = (!export.module_path.is_empty()).then(|| export.module_path.clone());
        let module_doc = self.export_doc(doc.source_id, &export).unwrap_or_default();
        Some((
            super::navigation::hover_contents(
                context,
                &format!("mod {}", export.name),
                &module_doc,
            ),
            span,
        ))
    }

    /// Resolve goto-definition for a module segment in a `use` import or qualified path,
    /// jumping to the target module file (for file modules / dependency roots) or inline `mod`.
    pub(super) fn qualified_module_definition(
        &self,
        doc: &Document,
        offset: usize,
        allow_standalone: bool,
    ) -> Option<Value> {
        let (resolved, _) = qualified_module_path_at(doc, offset, allow_standalone)?;
        let export = self.resolve_qualified_module_export(doc, offset, &resolved)?;
        if let Some(target_module) = export.target_module.as_deref()
            && let Some(project) = self.project_for_source(doc.source_id)
            && let Some(index) = self.project_semantics(project)
            && let Some(source) = index
                .module_graph()
                .modules()
                .find(|module| module.path == target_module)
                .and_then(|module| module.source)
            && let Some(target_uri) = self.document_uri_for_source(source)
        {
            return Some(json!({
                "uri": target_uri,
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 0 }
                }
            }));
        }
        let span = export.span?;
        let target_uri = self.document_uri_for_source(span.source)?;
        let target_doc = self.documents.get(target_uri)?;
        Some(json!({
            "uri": target_uri,
            "range": range(&target_doc.text, span)
        }))
    }

    fn resolve_qualified_module_export(
        &self,
        doc: &Document,
        offset: usize,
        resolved: &str,
    ) -> Option<rils_frontend::analysis::ExternalModuleExport> {
        let declarations = self.completion_declarations(doc)?;
        let file_module = self.document_module(doc.source_id);
        let module = self
            .editor_analysis(doc)?
            .lexical_module(doc.source_id, offset)
            .unwrap_or(&file_module);
        let resolved_segments: Vec<String> = resolved.split("::").map(str::to_owned).collect();
        let export = declarations.resolve_export(module, &resolved_segments)?;
        (export.kind == SymbolKind::Module).then(|| export.clone())
    }
}

fn qualified_module_path_at(
    doc: &Document,
    offset: usize,
    allow_standalone: bool,
) -> Option<(String, Span)> {
    use TokenKind as K;
    let tokens = doc.tokens()?;
    let mut index = tokens.partition_point(|t| t.span.end <= offset);
    if !tokens
        .get(index)
        .is_some_and(|t| t.span.start <= offset && matches!(t.kind, K::Identifier(_)))
        && index > 0
        && tokens[index - 1].span.end == offset
        && matches!(tokens[index - 1].kind, K::Identifier(_))
    {
        index -= 1;
    }
    let token = tokens.get(index)?;
    if token.span.start > offset || !matches!(token.kind, K::Identifier(_)) {
        return None;
    }
    let mut start = index;
    while start >= 2
        && tokens[start - 1].kind == K::ColonColon
        && matches!(
            tokens[start - 2].kind,
            K::Identifier(_) | K::Crate | K::Super
        )
    {
        start -= 2;
    }
    let has_following_colon = tokens
        .get(index + 1)
        .is_some_and(|next| next.kind == K::ColonColon);
    if start == index && !has_following_colon && !allow_standalone {
        return None;
    }
    let segments: Vec<_> = tokens[start..=index]
        .iter()
        .step_by(2)
        .map(|t| text_at(&doc.text, t.span).to_owned())
        .collect();
    let raw_path = segments.join("::");
    let resolved = resolve_path_alias_at(&doc.text, &raw_path, offset);
    Some((resolved, token.span))
}

fn document(path: &str) -> Option<&'static BuiltinDocument> {
    static DOCUMENTS: LazyLock<HashMap<&str, OnceLock<BuiltinDocument>>> = LazyLock::new(|| {
        rils_builtins::BUILTINS
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    BuiltinKind::Primitive
                        | BuiltinKind::Struct
                        | BuiltinKind::Enum
                        | BuiltinKind::Trait
                ) && d.structural_sequence.is_none()
            })
            .map(|d| (d.path, OnceLock::new()))
            .collect()
    });
    Some(DOCUMENTS.get(path)?.get_or_init(|| {
        let declaration = rils_builtins::builtin(path).unwrap();
        let stem = format!("rils-stdlib:/{}", path.replace("::", "/"));
        let name = path.rsplit("::").next().unwrap();
        if let Some(source) = declaration.source
            && declaration.kind != BuiltinKind::Primitive
            && let Ok(tokens) = lex(source)
            && let Some(span) = tokens.windows(2).find_map(|pair| {
                (matches!(
                    pair[0].kind,
                    TokenKind::Struct | TokenKind::Enum | TokenKind::Trait
                ) && matches!(&pair[1].kind, TokenKind::Identifier(ident) if ident == name))
                .then_some(pair[1].span)
            })
        {
            return BuiltinDocument {
                uri: format!("{stem}.rils"),
                text: source.into(),
                name: span,
            };
        }
        let mut text = format!(
            "# {}\n\n{}\n",
            signature(declaration),
            declaration.documentation.trim()
        );
        if let Some(source) = declaration.source {
            text.push_str(&format!("\n```rils\n{}\n```\n", source.trim()));
        }
        BuiltinDocument {
            uri: format!("{stem}.md"),
            text: text.into(),
            name: Span::new(2, 2 + name.len()),
        }
    }))
}

pub(super) fn location(path: &str) -> Option<Value> {
    let doc = document(path)?;
    Some(json!({"uri": doc.uri, "range": range(&doc.text, doc.name)}))
}

pub(super) fn content(params: &Value) -> Result<Value, AnyError> {
    let path = string_at(params, &["path"])?;
    let doc = path
        .strip_prefix('/')
        .and_then(|s| s.rsplit_once('.'))
        .and_then(|(stem, _)| document(&stem.replace('/', "::")))
        .filter(|doc| doc.uri.strip_prefix("rils-stdlib:") == Some(&path))
        .ok_or_else(|| invalid_data("unknown standard library document"))?;
    Ok(json!({"text": doc.text, "selection": range(&doc.text, doc.name)}))
}
