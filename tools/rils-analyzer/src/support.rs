use super::*;

pub(super) fn intrinsic_completion(
    item: &rils_builtins::IntrinsicDeclaration,
    target: &Type,
) -> Value {
    let detail = rils_frontend::analysis::NativeMethod::intrinsic(item, target).detail();
    json!({
        "label": detail,
        "filterText": item.name,
        "insertText": item.name,
        "kind": 2,
        "detail": detail,
        "documentation": { "kind": "markdown", "value": item.documentation },
        "sortText": format!("0_{}", item.name)
    })
}

pub(super) fn builtin_member_completion(
    ty: &Type,
    member: &rils_builtins::BuiltinMember,
) -> Option<Value> {
    let constant = member.kind == rils_builtins::BuiltinMemberKind::Constant;
    let detail = if constant {
        rils_frontend::standard_library::builtin_associated_member_type(ty, member.name)
            .map(|value_type| format!("const {}: {value_type}", member.name))
    } else {
        rils_frontend::standard_library::builtin_member_type(ty, member.name)
            .and_then(|ty| rils_frontend::analysis::NativeMethod::member(member, ty))
            .map(|method| method.detail())
    }?;
    Some(json!({
        "label": if constant { member.name } else { &detail },
        "filterText": member.name,
        "insertText": member.name,
        "kind": if constant { 21 } else { 2 },
        "detail": detail,
        "documentation": { "kind": "markdown", "value": member.documentation },
        "sortText": format!("0_{}", member.name)
    }))
}

pub(super) fn builtin_trait_member_completion(
    ty: &Type,
    owner: &str,
    member: &rils_builtins::BuiltinMember,
) -> Option<Value> {
    let detail = rils_frontend::standard_library::builtin_trait_member_type(owner, ty, member.name)
        .and_then(|ty| rils_frontend::analysis::NativeMethod::member(member, ty))
        .map(|method| method.detail())?;
    Some(json!({
        "label": detail, "filterText": member.name, "insertText": member.name,
        "kind": 2, "detail": detail,
        "documentation": { "kind": "markdown", "value": member.documentation },
        "sortText": format!("0_{}", member.name)
    }))
}

/// Use the occurrence immediately to the left of the dot, including during edit recovery.
pub(super) fn receiver_at_dot<'a>(
    analysis: &'a DocumentAnalysis,
    source: rils_frontend::SourceId,
    text: &str,
    dot: usize,
) -> Option<&'a Type> {
    let end = text.get(..dot)?.trim_end().len();
    let direct = analysis
        .typeck_results
        .expression_type_ending_at(source, end)
        .map(|(_, ty)| ty)
        .or_else(|| {
            let mut inner_end = end;
            while inner_end > 0 && text.as_bytes()[inner_end - 1] == b')' {
                let open = matching_open_paren(text, inner_end - 1)?;
                let trimmed = &text[open + 1..inner_end - 1];
                let leading = trimmed.len() - trimmed.trim_start().len();
                let start = open + 1 + leading;
                let stop = open + 1 + trimmed.trim_end().len();
                if let Some((_, ty)) = analysis
                    .typeck_results
                    .expression_type_for_span(Span::in_source(source, start, stop))
                {
                    return Some(ty);
                }
                inner_end = stop;
            }
            None
        });
    direct
        .or_else(|| {
            let name = identifier_before(text, end)?;
            let span = Span::in_source(source, end - name.len(), end);
            analysis
                .symbols
                .iter()
                .find(|symbol| symbol.span == span && symbol.name == name)?
                .inferred_type
                .as_ref()
        })
        .filter(|ty| **ty != Type::Unknown)
}

fn matching_open_paren(text: &str, close: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(close) != Some(&b')') {
        return None;
    }
    let mut depth = 0usize;
    for index in (0..=close).rev() {
        match bytes[index] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

pub(super) fn method_completion_target(text: &str, byte_offset: usize) -> Option<(usize, String)> {
    let end = floor_char_boundary(text, byte_offset.min(text.len()));
    let before = &text[..end];
    let mut prefix_start = before.len();
    for (index, character) in before.char_indices().rev() {
        if character == '_' || character.is_alphanumeric() {
            prefix_start = index;
        } else {
            break;
        }
    }
    let dot_offset = prefix_start.checked_sub(1)?;
    (text.as_bytes().get(dot_offset) == Some(&b'.'))
        .then(|| (dot_offset, before[prefix_start..].to_owned()))
}

pub(super) fn identifier_before(text: &str, end: usize) -> Option<&str> {
    let before = &text[..floor_char_boundary(text, end.min(text.len()))];
    let mut start = before.len();
    for (index, character) in before.char_indices().rev() {
        if character == '_' || character.is_alphanumeric() {
            start = index;
        } else {
            break;
        }
    }
    (start < before.len()).then(|| &before[start..])
}

pub(super) fn analysis(document: &Document) -> Option<&DocumentAnalysis> {
    document.analysis.as_deref().ok()
}

pub(super) fn completion_target(text: &str, byte_offset: usize) -> Option<(String, String)> {
    let end = floor_char_boundary(text, byte_offset.min(text.len()));
    let before = &text[..end];
    let mut start = before.len();
    for (index, character) in before.char_indices().rev() {
        if character == ':' || character == '_' || character.is_alphanumeric() {
            start = index;
        } else {
            break;
        }
    }
    let token = &before[start..];
    let separator = token.rfind("::")?;
    let qualifier = &token[..separator];
    let member_prefix = &token[separator + 2..];
    if qualifier.is_empty()
        || !member_prefix
            .chars()
            .all(|character| character == '_' || character.is_alphanumeric())
    {
        return None;
    }
    Some((qualifier.to_owned(), member_prefix.to_owned()))
}

pub(super) fn use_tree_completion_target(
    text: &str,
    byte_offset: usize,
) -> Option<(String, String)> {
    let end = floor_char_boundary(text, byte_offset.min(text.len()));
    let before = &text[..end];
    let use_start = before.rfind("use ")? + "use ".len();
    let fragment = &before[use_start..];
    if fragment.contains(';') {
        return None;
    }
    let mut base = Vec::<String>::new();
    let mut stack = Vec::<Vec<String>>::new();
    let mut current = Vec::<String>::new();
    let mut identifier = String::new();
    let mut saw_group = false;
    let mut chars = fragment.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '_' || character.is_alphanumeric() {
            identifier.push(character);
            continue;
        }
        if character == ':' && chars.peek() == Some(&':') {
            chars.next();
            if !identifier.is_empty() {
                current.push(std::mem::take(&mut identifier));
            }
            continue;
        }
        match character {
            '{' => {
                if !identifier.is_empty() {
                    current.push(std::mem::take(&mut identifier));
                }
                stack.push(base.clone());
                base.extend(std::mem::take(&mut current));
                saw_group = true;
            }
            ',' => {
                identifier.clear();
                current.clear();
            }
            '}' => {
                identifier.clear();
                current.clear();
                base = stack.pop()?;
            }
            '*' => identifier.clear(),
            character if character.is_whitespace() => {}
            _ => return None,
        }
    }
    if !saw_group || stack.is_empty() {
        return None;
    }
    let prefix = identifier;
    base.extend(current);
    (!base.is_empty()).then(|| (base.join("::"), prefix))
}

pub(super) fn qualified_path_at(text: &str, byte_offset: usize) -> Option<String> {
    let offset = floor_char_boundary(text, byte_offset.min(text.len()));
    let allowed =
        |character: char| character == ':' || character == '_' || character.is_alphanumeric();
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
    let path = text[start..end].trim_matches(':');
    path.contains("::").then(|| path.to_owned())
}

pub(super) fn resolve_path_alias_at(text: &str, qualifier: &str, offset: usize) -> String {
    let (root, suffix) = qualifier
        .split_once("::")
        .map_or((qualifier, None), |(root, suffix)| (root, Some(suffix)));
    let imports = visible_use_imports_at(text, offset);
    if let Some(import) = imports
        .iter()
        .find(|import| import.binding_name() == Some(root))
    {
        let path = import.path.join("::");
        return suffix.map_or(path.clone(), |suffix| format!("{path}::{suffix}"));
    }
    qualifier.to_owned()
}

/// Extract `use` imports visible at `offset` directly from tokens so incomplete
/// edits elsewhere in the file (for example typing `fs::`) still resolve aliases.
fn visible_use_imports_at(text: &str, offset: usize) -> Vec<rils_frontend::ast::UseImport> {
    use rils_frontend::token::{Token, TokenKind as K};
    let tokens = lex(text)
        .or_else(|_| lex(&text[..floor_char_boundary(text, offset.min(text.len()))]))
        .unwrap_or_default();
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut scopes = vec![(0usize, usize::MAX)];
    let mut scope_stack = vec![0usize];
    let mut raw_uses: Vec<(usize, Vec<Token>)> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].kind {
            K::Use => {
                let current_scope = *scope_stack.last().expect("root scope");
                let mut use_tokens = Vec::new();
                let mut use_brace_depth = 0usize;
                while i < tokens.len() {
                    let kind = &tokens[i].kind;
                    if use_brace_depth == 0
                        && !use_tokens.is_empty()
                        && matches!(
                            kind,
                            K::Fn
                                | K::Struct
                                | K::Enum
                                | K::Trait
                                | K::Impl
                                | K::Let
                                | K::Const
                                | K::Static
                                | K::Mod
                                | K::Return
                                | K::If
                                | K::While
                                | K::For
                                | K::Loop
                                | K::Match
                                | K::Pub
                                | K::Use
                        )
                    {
                        break;
                    }
                    if *kind == K::RightBrace && use_brace_depth == 0 {
                        break;
                    }
                    use_tokens.push(tokens[i].clone());
                    match kind {
                        K::LeftBrace => use_brace_depth += 1,
                        K::RightBrace => use_brace_depth -= 1,
                        K::Semicolon if use_brace_depth == 0 => {
                            i += 1;
                            break;
                        }
                        _ => {}
                    }
                    i += 1;
                }
                if !use_tokens.is_empty() {
                    raw_uses.push((current_scope, use_tokens));
                }
            }
            K::LeftBrace => {
                let id = scopes.len();
                scopes.push((tokens[i].span.start, usize::MAX));
                scope_stack.push(id);
                i += 1;
            }
            K::RightBrace => {
                if scope_stack.len() > 1 {
                    let id = scope_stack.pop().unwrap();
                    scopes[id].1 = tokens[i].span.end;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    let clamped = offset.min(text.len());
    let mut visible: Vec<(usize, Vec<Token>)> = raw_uses
        .into_iter()
        .filter(|(scope_id, _)| {
            let (start, end) = scopes[*scope_id];
            start <= clamped && clamped <= end
        })
        .collect();
    // Prefer innermost lexical scopes first when resolving shadowed imports.
    visible.sort_by_key(|(scope_id, _)| std::cmp::Reverse(scopes[*scope_id].0));
    let mut imports = Vec::new();
    for (_, mut use_tokens) in visible {
        let Some(last) = use_tokens.last() else {
            continue;
        };
        let end = Span::in_source(last.span.source, last.span.end, last.span.end);
        if last.kind != K::Semicolon {
            use_tokens.push(Token::new(K::Semicolon, end));
        }
        if let Ok(program) = parse(use_tokens) {
            for statement in program.statements {
                if let Stmt::Use {
                    imports: stmt_imports,
                    ..
                } = statement
                {
                    imports.extend(stmt_imports);
                }
            }
        }
    }
    imports
}

pub(super) fn resolve_project_path(current: &str, qualifier: &str) -> Option<String> {
    let mut segments = qualifier.split("::").filter(|segment| !segment.is_empty());
    let first = segments.next()?;
    let mut resolved = match first {
        "crate" => Vec::new(),
        "self" => module_segments(current),
        "super" => {
            let mut path = module_segments(current);
            path.pop()?;
            path
        }
        name => vec![name.to_owned()],
    };
    for segment in segments {
        if segment == "super" {
            resolved.pop()?;
        } else if segment != "self" && segment != "crate" {
            resolved.push(segment.to_owned());
        }
    }
    Some(resolved.join("::"))
}

pub(super) fn module_segments(path: &str) -> Vec<String> {
    path.split("::")
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn declaration_name_span(statement: &Stmt, expected: &str) -> Option<Span> {
    match statement {
        Stmt::Function {
            name, name_span, ..
        }
        | Stmt::Struct {
            name, name_span, ..
        }
        | Stmt::Enum {
            name, name_span, ..
        }
        | Stmt::TypeAlias {
            name, name_span, ..
        }
        | Stmt::Trait {
            name, name_span, ..
        }
        | Stmt::Module {
            name, name_span, ..
        } if name == expected => Some(*name_span),
        Stmt::Use { imports, .. } => imports.iter().find_map(|import| {
            (import.binding_name() == Some(expected))
                .then_some(import.alias_span.unwrap_or(import.name_span))
        }),
        _ => None,
    }
}

pub(super) fn split_qualified_name(name: &str) -> Result<(&str, &str), ()> {
    name.rsplit_once("::").ok_or(())
}

pub(super) fn signature_declaration(name: &str, signature: &FunctionSignature) -> String {
    function_declaration(name, &signature.as_type())
}

pub(super) fn host_function_detail(
    name: &str,
    function: &rils_host::HostFunctionDeclaration,
) -> String {
    let mut parameters = function
        .signature
        .parameters
        .as_ref()
        .map(|types| types.iter().map(Type::to_string).collect::<Vec<_>>())
        .unwrap_or_else(|| vec!["...".into()]);
    if let (Some(receiver), Some(first)) = (function.receiver, parameters.first_mut()) {
        *first = receiver.as_str().to_owned();
    }
    format!(
        "fn {name}({}) -> {}",
        parameters.join(", "),
        function.signature.return_type
    )
}

pub(super) fn diagnostics<T: std::borrow::Borrow<DocumentAnalysis>>(
    text: &str,
    result: &Result<T, FrontendError>,
) -> Vec<Value> {
    match result {
        Ok(analysis) => {
            let diagnostics = &analysis.borrow().diagnostics;
            if diagnostics.is_empty() {
                return Vec::new();
            }
            let lines = LineIndex::new(text);
            diagnostics
                .iter()
                .map(|diagnostic| {
                    json!({
                        "range": lines.range(text, diagnostic.span),
                        "severity": match diagnostic.severity {
                            DiagnosticSeverity::Error => 1,
                            DiagnosticSeverity::Warning => 2,
                        },
                        "source": "rils",
                        "message": diagnostic.message
                    })
                })
                .collect()
        }
        Err(error) => vec![json!({
            "range": range(text, error.span()),
            "severity": 1,
            "source": "rils",
            "message": error.to_string()
        })],
    }
}

pub(super) fn string_at(value: &Value, path: &[&str]) -> Result<String, AnyError> {
    let mut current = value;
    for segment in path {
        current = current
            .get(*segment)
            .ok_or_else(|| invalid_data(format!("missing `{}`", path.join("."))))?;
    }
    current
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| invalid_data(format!("`{}` is not a string", path.join("."))))
}

pub(super) fn u32_at(value: &Value, path: &[&str]) -> Result<u32, AnyError> {
    let mut current = value;
    for segment in path {
        current = current
            .get(*segment)
            .ok_or_else(|| invalid_data(format!("missing `{}`", path.join("."))))?;
    }
    current
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
        .ok_or_else(|| invalid_data(format!("`{}` is not a u32", path.join("."))))
}

pub(super) fn invalid_data(message: impl Into<String>) -> AnyError {
    Box::new(io::Error::new(io::ErrorKind::InvalidData, message.into()))
}

pub(super) struct LineIndex {
    line_starts: Vec<usize>,
}

impl LineIndex {
    pub(super) fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        for (index, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(index + 1);
            }
        }
        Self { line_starts }
    }

    pub(super) fn position(&self, text: &str, byte_offset: usize) -> [u32; 2] {
        let safe_offset = floor_char_boundary(text, byte_offset.min(text.len()));
        let line_index = self
            .line_starts
            .partition_point(|&start| start <= safe_offset)
            .saturating_sub(1);
        let line_start = self.line_starts[line_index];
        let character = text[line_start..safe_offset].encode_utf16().count() as u32;
        [line_index as u32, character]
    }

    pub(super) fn range(&self, text: &str, span: Span) -> Value {
        let start = self.position(text, span.start);
        let end = self.position(text, span.end);
        json!({
            "start": {
                "line": start[0],
                "character": start[1]
            },
            "end": {
                "line": end[0],
                "character": end[1]
            }
        })
    }

    pub(super) fn offset(&self, text: &str, target_line: u32, target_character: u32) -> usize {
        let Some(&line_start) = self.line_starts.get(target_line as usize) else {
            return text.len();
        };
        let line_end = self
            .line_starts
            .get(target_line as usize + 1)
            .copied()
            .unwrap_or(text.len());
        let mut character = 0_u32;
        for (relative, value) in text[line_start..line_end].char_indices() {
            if character >= target_character || value == '\n' {
                return line_start + relative;
            }
            character += value.len_utf16() as u32;
        }
        line_end
    }
}

pub(super) fn range(text: &str, span: Span) -> Value {
    let start = position(text, span.start);
    let end = position(text, span.end);
    json!({
        "start": {
            "line": start[0],
            "character": start[1]
        },
        "end": {
            "line": end[0],
            "character": end[1]
        }
    })
}

pub(super) fn position(text: &str, byte_offset: usize) -> [u32; 2] {
    let safe_offset = byte_offset.min(text.len());
    let before = &text[..floor_char_boundary(text, safe_offset)];
    let line = before.bytes().filter(|byte| *byte == b'\n').count() as u32;
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    let character = before[line_start..].encode_utf16().count() as u32;
    [line, character]
}

pub(super) fn offset(text: &str, target_line: u32, target_character: u32) -> usize {
    let mut line = 0_u32;
    let mut character = 0_u32;
    for (index, value) in text.char_indices() {
        if line == target_line && character >= target_character {
            return index;
        }
        if value == '\n' {
            if line == target_line {
                return index;
            }
            line += 1;
            character = 0;
        } else if line == target_line {
            character += value.len_utf16() as u32;
        }
    }
    text.len()
}

pub(super) fn floor_char_boundary(text: &str, mut offset: usize) -> usize {
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

pub(super) fn text_at(text: &str, span: Span) -> &str {
    let start = floor_char_boundary(text, span.start.min(text.len()));
    let end = floor_char_boundary(text, span.end.min(text.len()));
    &text[start..end.max(start)]
}

pub(super) fn kind_label(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Variable => "let",
        SymbolKind::Parameter => "parameter",
        SymbolKind::Function => "fn",
        SymbolKind::Macro => "macro",
        SymbolKind::Type => "type",
        SymbolKind::Trait => "trait",
        SymbolKind::Method => "method",
        SymbolKind::Field => "field",
        SymbolKind::Variant => "variant",
        SymbolKind::Module => "module",
    }
}

pub(super) fn function_declaration(name: &str, ty: &Type) -> String {
    match ty {
        Type::Function {
            parameters: Some(parameters),
            return_type,
        } => {
            let mut generics = Vec::new();
            for parameter in parameters {
                match parameter {
                    Type::BoundVariable { name, bounds } => {
                        let bounds = bounds
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(" + ");
                        let declaration = format!("{name}: {bounds}");
                        if !generics.contains(&declaration) {
                            generics.push(declaration);
                        }
                    }
                    Type::ArrayParameter { length, .. } => {
                        let declaration = format!("const {length}: usize");
                        if !generics.contains(&declaration) {
                            generics.push(declaration);
                        }
                    }
                    _ => {}
                }
            }
            let generics = if generics.is_empty() {
                String::new()
            } else {
                format!("<{}>", generics.join(", "))
            };
            let parameters = parameters
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!("fn {name}{generics}({parameters}) -> {return_type}")
        }
        _ => format!("fn {name}: {ty}"),
    }
}

pub(super) fn document_symbol_kind(kind: SymbolKind) -> u32 {
    match kind {
        SymbolKind::Variable | SymbolKind::Parameter => 13,
        SymbolKind::Function => 12,
        SymbolKind::Macro => 12,
        SymbolKind::Type => 23,
        SymbolKind::Trait => 11,
        SymbolKind::Method => 6,
        SymbolKind::Field => 8,
        SymbolKind::Variant => 22,
        SymbolKind::Module => 2,
    }
}

pub(super) fn semantic_token_kind(kind: SymbolKind) -> u32 {
    match kind {
        SymbolKind::Variable => 0,
        SymbolKind::Parameter => 1,
        SymbolKind::Function => 2,
        SymbolKind::Macro => 12,
        SymbolKind::Type => 3,
        SymbolKind::Trait => 6,
        SymbolKind::Field => 7,
        SymbolKind::Method => 8,
        SymbolKind::Variant => 9,
        SymbolKind::Module => 10,
    }
}

pub(super) fn compatible_symbol_kinds(left: SymbolKind, right: SymbolKind) -> bool {
    left == right
        || matches!(
            (left, right),
            (SymbolKind::Type, SymbolKind::Module) | (SymbolKind::Module, SymbolKind::Type)
        )
}

pub(super) fn workspace_roots(initialization: &Value) -> Vec<PathBuf> {
    let mut roots = initialization
        .get("workspaceFolders")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|folder| folder.get("uri").and_then(Value::as_str))
        .filter_map(file_uri_to_path)
        .collect::<Vec<_>>();
    if roots.is_empty()
        && let Some(root) = initialization
            .get("rootUri")
            .and_then(Value::as_str)
            .and_then(file_uri_to_path)
    {
        roots.push(root);
    }
    roots
}

pub(super) fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let encoded = uri.strip_prefix("file://")?;
    let bytes = encoded.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = hex(bytes[index + 1])?;
            let low = hex(bytes[index + 2])?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    let mut path = String::from_utf8(decoded).ok()?;
    if cfg!(windows)
        && path.starts_with('/')
        && path.as_bytes().get(2).is_some_and(|byte| *byte == b':')
    {
        path.remove(0);
    }
    Some(PathBuf::from(path))
}

pub(super) fn path_to_file_uri(path: &Path) -> String {
    let path = path
        .canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned();
    let path = path
        .strip_prefix(r"\\?\")
        .unwrap_or(&path)
        .replace('\\', "/");
    let encoded = percent_encode_path(&path);
    if path.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

/// Convert equivalent file URI spellings (for example VS Code's percent-encoded
/// Windows drive URI) to the single spelling used by the workspace index.
pub(super) fn normalize_document_uri(uri: &str) -> String {
    file_uri_to_path(uri).map_or_else(|| uri.to_owned(), |path| path_to_file_uri(&path))
}

pub(super) fn percent_encode_path(path: &str) -> String {
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b':' | b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

pub(super) fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
