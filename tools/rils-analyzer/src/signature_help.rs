use super::*;
use rils_frontend::token::{Token, TokenKind};

impl Server {
    pub(super) fn signature_help(&self, params: &Value) -> Result<Value, AnyError> {
        let (_, document, offset) = self.document_and_offset(params)?;
        let recovered = self.recovered_document(document);
        let context = if let Some(recovered) = recovered {
            active_call(
                recovered
                    .tokens
                    .iter()
                    .take_while(|t| t.span.start < offset),
            )
        } else {
            call_context(&document.text, offset)
        };
        let Some(context) = context else {
            return Ok(Value::Null);
        };
        let current_analysis = analysis(document).or_else(|| recovered.map(|view| &view.analysis));
        if context.is_macro {
            if let Some(response) = self.macro_signature_help(
                current_analysis,
                document.source_id,
                &document.text,
                &context,
            ) {
                return Ok(response);
            }
            return Ok(Value::Null);
        }
        let declarations = recovered
            .map(|view| &view.declarations)
            .or_else(|| self.completion_declarations(document));
        let selected = context.callee.and_then(|(start, end)| {
            let span = Span::in_source(document.source_id, start, end);
            let method = current_analysis?.selected_method(span)?;
            let name = document.text.get(start..end)?;
            let doc = self.selected_method_doc(document, method, name);
            Some((name.to_owned(), method.signature.clone(), doc))
        });
        let signatures = if let Some(method) = selected {
            vec![method]
        } else if let Some(signatures) = self.host_signatures_at_call(
            current_analysis,
            document.source_id,
            &document.text,
            context.open,
        ) {
            signatures
                .into_iter()
                .map(|(name, signature)| (name, signature, None))
                .collect()
        } else if let Some((name, signature)) = current_analysis
            .and_then(|analysis| {
                bound_signature_at_call(analysis, document.source_id, &document.text, context.open)
                    .or_else(|| {
                        semantic_signature_at_call(
                            analysis,
                            document.source_id,
                            &document.text,
                            context.open,
                        )
                    })
            })
            .or_else(|| {
                current_analysis.and_then(|analysis| {
                    signature_at_call(analysis, document.source_id, &document.text, context.open)
                })
            })
            .or_else(|| {
                current_analysis.and_then(|analysis| {
                    builtin_signature_at_call(
                        analysis,
                        declarations,
                        document.source_id,
                        &document.text,
                        context.open,
                    )
                })
            })
        {
            let doc = self.call_signature_doc(
                current_analysis,
                declarations,
                document.source_id,
                &document.text,
                &context,
            );
            vec![(name, signature, doc)]
        } else {
            return Ok(Value::Null);
        };
        let active_signature = signatures
            .iter()
            .position(|(_, signature, _)| {
                signature
                    .parameters
                    .as_ref()
                    .is_some_and(|parameters| context.argument < parameters.len())
            })
            .unwrap_or(0);
        let parameters = signatures[active_signature]
            .1
            .parameters
            .clone()
            .unwrap_or_default();
        let active_parameter = if parameters.is_empty() {
            0
        } else {
            context.argument.min(parameters.len() - 1)
        };
        let signature_items = signatures
            .iter()
            .map(|(name, signature, doc)| {
                let labels = signature
                    .parameters
                    .as_ref()
                    .into_iter()
                    .flatten()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>();
                let mut item = json!({
                    "label": signature_declaration(name, signature),
                    "parameters": labels.iter().map(|label| json!({ "label": label })).collect::<Vec<_>>()
                });
                if let Some(doc) = doc {
                    item["documentation"] = doc_comments::markdown_doc(doc);
                }
                item
            })
            .collect::<Vec<_>>();
        Ok(json!({
            "signatures": signature_items,
            "activeSignature": active_signature,
            "activeParameter": active_parameter
        }))
    }

    fn host_signatures_at_call(
        &self,
        analysis: Option<&DocumentAnalysis>,
        source: rils_frontend::SourceId,
        text: &str,
        open: usize,
    ) -> Option<Vec<(String, FunctionSignature)>> {
        if let Some(analysis) = analysis
            && let Some((name, receiver_type)) = member_call_receiver(analysis, source, text, open)
        {
            let receiver_type = peel_receiver_deref(receiver_type, None);
            if let Type::Named {
                name: receiver_type,
                arguments,
            } = receiver_type
                && arguments.is_empty()
            {
                let signatures = self
                    .host_for_source(source)
                    .receiver_methods(&receiver_type)
                    .into_iter()
                    .filter(|function| {
                        function
                            .name
                            .rsplit_once("::")
                            .is_some_and(|(_, member)| member == name)
                    })
                    .map(|function| {
                        let mut signature = function.signature.clone();
                        if let Some(parameters) = signature.parameters.as_mut()
                            && !parameters.is_empty()
                        {
                            parameters.remove(0);
                        }
                        (name.clone(), signature)
                    })
                    .collect::<Vec<_>>();
                if !signatures.is_empty() {
                    return Some(signatures);
                }
            }
        }
        let path = qualified_path_before(text, open)?;
        let end = text.get(..open)?.trim_end().len();
        let start = end.checked_sub(path.len())?;
        if text.get(..start)?.trim_end().ends_with('.') {
            return None;
        }
        let (root, suffix) = path
            .split_once("::")
            .map_or((path.as_str(), None), |(root, suffix)| (root, Some(suffix)));
        let visible = analysis?
            .visible_names(source, start)
            .into_iter()
            .find(|binding| binding.name == root);
        let resolved = match visible {
            Some(binding) if binding.canonical_path.is_some() => {
                let root = binding.canonical_path?;
                suffix.map_or_else(|| root.clone(), |suffix| format!("{root}::{suffix}"))
            }
            Some(binding) if binding.definition_span.is_some() => return None,
            _ => path,
        };
        let name = resolved.rsplit("::").next()?.to_owned();
        let signatures = self
            .host_for_source(source)
            .functions_named(&resolved)
            .map(|function| {
                let mut signature = function.signature.clone();
                if function.receiver.is_some()
                    && let Some(parameters) = signature.parameters.as_mut()
                    && !parameters.is_empty()
                {
                    parameters.remove(0);
                }
                (name.clone(), signature)
            })
            .collect::<Vec<_>>();
        (!signatures.is_empty()).then_some(signatures)
    }

    fn call_signature_doc(
        &self,
        analysis: Option<&DocumentAnalysis>,
        declarations: Option<&DeclarationTypeResolver>,
        source: SourceId,
        text: &str,
        context: &CallContext,
    ) -> Option<String> {
        let analysis = analysis?;
        if let Some((start, end)) = context.callee
            && let Some(symbol) = analysis.symbols.iter().find(|symbol| {
                symbol.span.source == source && symbol.span.start <= start && end <= symbol.span.end
            })
        {
            if let Some(doc) = symbol
                .definition_span
                .and_then(|span| self.symbol_doc(symbol.kind, span))
            {
                return Some(doc);
            }
            if let Some(rils_frontend::analysis::ExternalFunction::Builtin(path)) =
                &symbol.external_function
                && let Some(decl) = rils_builtins::builtin_function(path)
                && !decl.documentation.trim().is_empty()
            {
                return Some(decl.documentation.trim().to_owned());
            }
        }
        if let Some((_, rils_frontend::ResolvedCall::Definition(def_id))) = analysis
            .typeck_results
            .resolved_call_containing(source, context.open)
            && let Some(def) = analysis.def_map.definition(*def_id)
            && let Some(doc) = self.symbol_doc(def.kind, def.span)
        {
            return Some(doc);
        }
        if let Some(name) = identifier_before(text, context.open)
            && let Some(dot) = text[..context.open]
                .trim_end()
                .len()
                .checked_sub(name.len() + 1)
            && text.as_bytes().get(dot) == Some(&b'.')
        {
            let mut candidates = analysis
                .bound_trait_members_at(source, dot)
                .iter()
                .filter(|(_, member, _)| member == name);
            if let Some((owner, member, _)) = candidates.next()
                && candidates.next().is_none()
                && let Some(span) =
                    declarations.and_then(|decls| decls.trait_member_span(owner, member))
                && let Some(doc) = self.symbol_doc(SymbolKind::Method, span)
            {
                return Some(doc);
            }
        }
        None
    }
}

fn semantic_signature_at_call(
    analysis: &DocumentAnalysis,
    source: rils_frontend::SourceId,
    text: &str,
    open: usize,
) -> Option<(String, FunctionSignature)> {
    let (id, call) = analysis
        .typeck_results
        .resolved_call_containing(source, open)?;
    let end = text.get(..open)?.trim_end().len();
    let (callee, _) = analysis
        .typeck_results
        .expression_type_ending_at(source, end)?;
    if analysis.typeck_results.expression_span(id)?.start
        != analysis.typeck_results.expression_span(callee)?.start
    {
        return None;
    }
    match call {
        rils_frontend::ResolvedCall::SumConstructor { name } => function_signature(
            (*name).into(),
            rils_frontend::standard_library::standard_variant_type(name)?,
        ),
        rils_frontend::ResolvedCall::Definition(definition) => {
            let definition = analysis.def_map.definition(*definition)?;
            let (name, mut signature) =
                function_signature(definition.name.clone(), definition.inferred_type.clone()?)?;
            if definition.kind == SymbolKind::Method
                && member_call_receiver(analysis, source, text, open).is_some()
                && let Some(parameters) = &mut signature.parameters
                && !parameters.is_empty()
            {
                parameters.remove(0);
            }
            Some((name, signature))
        }
        rils_frontend::ResolvedCall::BuiltinImpl {
            implementation,
            method,
            receiver,
            target,
            trait_type,
        } => {
            let specialized = rils_frontend::specialize_builtin_impl(
                implementation,
                target,
                trait_type.as_ref(),
                method,
            )?;
            let mut parameters = specialized
                .parameters
                .into_iter()
                .map(|parameter| parameter.type_annotation)
                .collect::<Option<Vec<_>>>()?;
            if receiver.is_some()
                && member_call_receiver(analysis, source, text, open).is_some()
                && !parameters.is_empty()
            {
                parameters.remove(0);
            }
            Some((
                method.clone(),
                FunctionSignature::fixed(parameters, specialized.return_type.unwrap_or(Type::Unit)),
            ))
        }
        rils_frontend::ResolvedCall::TraitDefault {
            trait_name, method, ..
        } => {
            let (_, receiver_type) = member_call_receiver(analysis, source, text, open)?;
            let member_type =
                rils_frontend::standard_library::builtin_member_type(receiver_type, method)
                    .or_else(|| {
                        rils_frontend::standard_library::builtin_trait_member_type(
                            trait_name,
                            receiver_type,
                            method,
                        )
                    })?;
            function_signature((*method).into(), member_type)
        }
        rils_frontend::ResolvedCall::NumericIntrinsic { symbol, .. } => {
            let (_, receiver_type) = member_call_receiver(analysis, source, text, open)?;
            let receiver_type = peel_receiver_deref(receiver_type, None);
            let intrinsic = rils_builtins::intrinsic(symbol)?;
            let member_type = match receiver_type {
                Type::Integer(integer) => {
                    rils_frontend::standard_library::integer_intrinsic_type(intrinsic, integer)
                }
                Type::Float(float) => {
                    rils_frontend::standard_library::float_intrinsic_type(intrinsic, float)
                }
                _ => return None,
            };
            function_signature(intrinsic.name.into(), member_type)
        }
        rils_frontend::ResolvedCall::Native { symbol, .. } => {
            let (_, receiver_type) = member_call_receiver(analysis, source, text, open)?;
            let (owner, member) = rils_builtins::native_member_owner(symbol)?;
            let peeled = peel_receiver_deref(receiver_type, None);
            let member_type =
                rils_frontend::standard_library::builtin_member_type(receiver_type, member.name)
                    .or_else(|| {
                        rils_frontend::standard_library::builtin_member_type(&peeled, member.name)
                    })
                    .or_else(|| {
                        (owner.kind == rils_builtins::BuiltinKind::Trait)
                            .then(|| {
                                rils_frontend::standard_library::builtin_trait_member_type(
                                    owner.path,
                                    receiver_type,
                                    member.name,
                                )
                                .or_else(|| {
                                    rils_frontend::standard_library::builtin_trait_member_type(
                                        owner.path,
                                        &peeled,
                                        member.name,
                                    )
                                })
                            })
                            .flatten()
                    })?;
            function_signature(member.name.into(), member_type)
        }
        rils_frontend::ResolvedCall::Host { .. } => None,
        rils_frontend::ResolvedCall::Import {
            name, signature, ..
        } => Some((
            name.rsplit("::").next().unwrap_or(name).to_owned(),
            signature.clone(),
        )),
    }
}

fn bound_signature_at_call(
    analysis: &DocumentAnalysis,
    source: rils_frontend::SourceId,
    text: &str,
    open: usize,
) -> Option<(String, FunctionSignature)> {
    let name = identifier_before(text, open)?;
    let dot = text[..open].trim_end().len().checked_sub(name.len() + 1)?;
    if text.as_bytes().get(dot) != Some(&b'.') {
        return None;
    }
    let mut candidates = analysis
        .bound_trait_members_at(source, dot)
        .iter()
        .filter(|(_, member, _)| member == name);
    let (_, _, signature) = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    function_signature(name.to_owned(), signature.clone())
}

fn member_call_receiver<'a>(
    analysis: &'a DocumentAnalysis,
    source: rils_frontend::SourceId,
    text: &str,
    open: usize,
) -> Option<(String, &'a Type)> {
    let name = identifier_before(text, open)?.to_owned();
    let name_start = text[..open].trim_end().len().checked_sub(name.len())?;
    let dot = name_start.checked_sub(1)?;
    if text.as_bytes().get(dot) != Some(&b'.') {
        return None;
    }
    let receiver_type = receiver_at_dot(analysis, source, text, dot)?;
    Some((name, receiver_type))
}

fn peel_receiver_deref(
    ty: &Type,
    declarations: Option<&rils_frontend::semantic::DeclarationTypeResolver>,
) -> Type {
    let mut current = ty.clone();
    let mut visited = std::collections::HashSet::new();
    for _ in 0..32 {
        if !visited.insert(current.to_string()) {
            break;
        }
        if let Some(decls) = declarations {
            if let Some(next) = decls.deref_step(&current) {
                current = next;
                continue;
            }
            break;
        }
        match current {
            Type::Reference { inner, .. } => current = *inner,
            Type::Named {
                name,
                mut arguments,
            } if matches!(name.as_str(), "Box" | "core::boxed::Box") && arguments.len() == 1 => {
                current = arguments.pop().expect("len checked");
            }
            Type::String => current = Type::Str,
            _ => break,
        }
    }
    current
}

fn builtin_signature_at_call(
    analysis: &DocumentAnalysis,
    declarations: Option<&rils_frontend::semantic::DeclarationTypeResolver>,
    source: rils_frontend::SourceId,
    text: &str,
    open: usize,
) -> Option<(String, FunctionSignature)> {
    let (name, receiver_type) = member_call_receiver(analysis, source, text, open)?;
    let resolved_target = declarations
        .map(|decls| decls.resolve_member_target(receiver_type, &name).0)
        .unwrap_or_else(|| receiver_type.clone());
    if let Some(member_type) =
        rils_frontend::standard_library::builtin_member_type(&resolved_target, &name)
    {
        return function_signature(name, member_type);
    }
    let peeled_receiver = peel_receiver_deref(receiver_type, declarations);
    if let Type::Integer(integer) = &peeled_receiver
        && let Some(intrinsic) = rils_builtins::integer_method(&name)
    {
        return function_signature(
            name,
            rils_frontend::standard_library::integer_intrinsic_type(intrinsic, *integer),
        );
    }
    if let Type::Float(float) = &peeled_receiver
        && let Some(intrinsic) = rils_builtins::float_method(&name)
    {
        return function_signature(
            name,
            rils_frontend::standard_library::float_intrinsic_type(intrinsic, *float),
        );
    }
    if let Some(member_type) =
        rils_frontend::standard_library::builtin_member_type(&peeled_receiver, &name)
    {
        return function_signature(name, member_type);
    }
    let signature = declarations?
        .builtin_inherent_member_signature(&resolved_target, &name)
        .or_else(|| declarations?.builtin_inherent_member_signature(&peeled_receiver, &name))?;
    Some((name, signature))
}

fn function_signature(name: String, member_type: Type) -> Option<(String, FunctionSignature)> {
    let Type::Function {
        parameters,
        return_type,
    } = member_type
    else {
        return None;
    };
    Some((
        name,
        FunctionSignature {
            parameters,
            return_type: *return_type,
        },
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CallContext {
    open: usize,
    argument: usize,
    has_semicolon: bool,
    callee: Option<(usize, usize)>,
    is_macro: bool,
}

fn call_context(text: &str, offset: usize) -> Option<CallContext> {
    let tokens = lex(&text[..floor_char_boundary(text, offset.min(text.len()))]).ok()?;
    active_call(tokens.iter())
}

fn active_call<'a>(tokens: impl Iterator<Item = &'a Token>) -> Option<CallContext> {
    let mut stack = Vec::<Delimiter>::new();
    let mut identifier = None;
    let mut macro_callee = None;
    for token in tokens {
        let previous = identifier.take();
        let previous_macro = macro_callee.take();
        match token.kind {
            TokenKind::Identifier(_) => identifier = Some((token.span.start, token.span.end)),
            TokenKind::Bang => macro_callee = previous,
            TokenKind::LeftParen => {
                let (callee, is_macro) = if previous_macro.is_some() {
                    (previous_macro, true)
                } else {
                    (previous, false)
                };
                stack.push(Delimiter::Call(CallContext {
                    open: token.span.start,
                    argument: 0,
                    has_semicolon: false,
                    callee,
                    is_macro,
                }));
            }
            TokenKind::LeftBracket => {
                if previous_macro.is_some() {
                    stack.push(Delimiter::Call(CallContext {
                        open: token.span.start,
                        argument: 0,
                        has_semicolon: false,
                        callee: previous_macro,
                        is_macro: true,
                    }));
                } else {
                    stack.push(Delimiter::Bracket);
                }
            }
            TokenKind::LeftBrace => {
                if previous_macro.is_some() {
                    stack.push(Delimiter::Call(CallContext {
                        open: token.span.start,
                        argument: 0,
                        has_semicolon: false,
                        callee: previous_macro,
                        is_macro: true,
                    }));
                } else {
                    stack.push(Delimiter::Brace);
                }
            }
            TokenKind::Comma => {
                if let Some(Delimiter::Call(context)) = stack.last_mut() {
                    context.argument += 1;
                }
            }
            TokenKind::Semicolon => {
                if let Some(Delimiter::Call(context)) = stack.last_mut()
                    && context.is_macro
                {
                    context.has_semicolon = true;
                }
            }
            TokenKind::RightParen | TokenKind::RightBracket | TokenKind::RightBrace => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack
        .into_iter()
        .rev()
        .find_map(|delimiter| match delimiter {
            Delimiter::Call(context) => Some(context),
            Delimiter::Bracket | Delimiter::Brace => None,
        })
}

impl Server {
    fn macro_signature_help(
        &self,
        current_analysis: Option<&DocumentAnalysis>,
        source: rils_frontend::SourceId,
        text: &str,
        context: &CallContext,
    ) -> Option<Value> {
        let (start, end) = context.callee?;
        let name = text.get(start..end)?;
        if let Some(declaration) = rils_builtins::macro_declaration(name)
            && let Some(entry) = declaration.entry
            && !entry.macro_signatures.is_empty()
        {
            let active_signature = if context.has_semicolon {
                entry
                    .macro_signatures
                    .iter()
                    .position(|sig| sig.separator.contains(';'))
                    .unwrap_or(0)
            } else {
                0
            };
            let active_sig = &entry.macro_signatures[active_signature];
            let active_parameter = if active_sig.parameters.is_empty() {
                0
            } else if active_sig.separator.contains(';') {
                usize::from(context.has_semicolon).min(active_sig.parameters.len() - 1)
            } else {
                context.argument.min(active_sig.parameters.len() - 1)
            };
            let doc = (!declaration.documentation.is_empty()).then_some(declaration.documentation);
            let signatures = entry
                .macro_signatures
                .iter()
                .map(|sig| {
                    let (open, close) = sig.delimiters;
                    let label = format!(
                        "macro {name}!{open}{}{close} -> {}",
                        sig.parameters.join(sig.separator),
                        sig.return_type
                    );
                    let mut item = json!({
                        "label": label,
                        "parameters": sig
                            .parameters
                            .iter()
                            .map(|param| json!({ "label": param }))
                            .collect::<Vec<_>>(),
                    });
                    if let Some(doc) = doc {
                        item["documentation"] = json!({
                            "kind": "markdown",
                            "value": doc,
                        });
                    }
                    item
                })
                .collect::<Vec<_>>();
            return Some(json!({
                "signatures": signatures,
                "activeSignature": active_signature,
                "activeParameter": active_parameter,
            }));
        }
        // User-defined script macro in the current document: extract the first matcher header.
        let def_span = current_analysis?.symbols.iter().find_map(|symbol| {
            (symbol.kind == SymbolKind::Macro
                && symbol.is_definition
                && symbol.span.source == source
                && symbol.name == name)
                .then_some(symbol.span)
        })?;
        let rest = text.get(def_span.end..)?.trim_start();
        let matcher_source = rest.strip_prefix('{').map_or(rest, str::trim_start);
        let (open_ch, close_ch) = match matcher_source.chars().next()? {
            '(' => ('(', ')'),
            '[' => ('[', ']'),
            '{' => ('{', '}'),
            _ => return None,
        };
        let mut depth = 0usize;
        let mut close_rel = None;
        for (index, ch) in matcher_source.char_indices() {
            if ch == open_ch {
                depth += 1;
            } else if ch == close_ch {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close_rel = Some(index);
                    break;
                }
            }
        }
        let close_rel = close_rel?;
        let params_raw = matcher_source[1..close_rel].trim();
        let parameters: Vec<String> = if params_raw.is_empty() {
            Vec::new()
        } else {
            params_raw
                .split(',')
                .map(|part| part.trim().to_owned())
                .filter(|part| !part.is_empty())
                .collect()
        };
        let label = format!("macro {name}!{open_ch}{}{close_ch}", parameters.join(", "));
        let active_parameter = if parameters.is_empty() {
            0
        } else {
            context.argument.min(parameters.len() - 1)
        };
        let mut signature_item = json!({
            "label": label,
            "parameters": parameters.iter().map(|param| json!({ "label": param })).collect::<Vec<_>>(),
        });
        if let Some(doc) = self.symbol_doc(SymbolKind::Macro, def_span) {
            signature_item["documentation"] = doc_comments::markdown_doc(&doc);
        }
        Some(json!({
            "signatures": [signature_item],
            "activeSignature": 0,
            "activeParameter": active_parameter,
        }))
    }
}

enum Delimiter {
    Call(CallContext),
    Bracket,
    Brace,
}

fn signature_at_call(
    analysis: &DocumentAnalysis,
    source: rils_frontend::SourceId,
    text: &str,
    open: usize,
) -> Option<(String, FunctionSignature)> {
    let symbol = analysis
        .symbols
        .iter()
        .filter(|symbol| {
            symbol.span.source == source
                && matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method)
                && symbol.span.end <= open
                && text[symbol.span.end..open]
                    .chars()
                    .all(|character| character.is_whitespace())
        })
        .max_by_key(|symbol| symbol.span.end)?;
    let Type::Function {
        parameters,
        return_type,
    } = symbol.inferred_type.as_ref()?
    else {
        return None;
    };
    Some((
        symbol.name.clone(),
        FunctionSignature {
            parameters: parameters.clone(),
            return_type: (**return_type).clone(),
        },
    ))
}

fn qualified_path_before(text: &str, open: usize) -> Option<String> {
    let before = &text[..floor_char_boundary(text, open.min(text.len()))];
    let end = before.trim_end().len();
    let mut start = end;
    for (index, character) in before[..end].char_indices().rev() {
        if character == ':' || character == '_' || character.is_alphanumeric() {
            start = index;
        } else {
            break;
        }
    }
    (start < end).then(|| before[start..end].trim_matches(':').to_owned())
}

#[cfg(test)]
#[path = "../tests/unit/signature_help.rs"]
mod unit_tests;
