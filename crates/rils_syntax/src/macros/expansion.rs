use super::*;
use crate::{
    cursor::TokenStream,
    token_tree::{Delimiter, TokenTree},
};

pub(super) fn expand_sequence(
    stream: &TokenStream,
    definitions: &HashMap<String, MacroTemplate>,
    stack: &mut Vec<String>,
    editor: bool,
) -> Result<TokenStream, ParseError> {
    let trees = stream.trees();
    let mut output = Vec::new();
    let mut current = 0;
    while current < trees.len() {
        let tree = &trees[current];
        if let TokenTree::Group {
            delimiter,
            open,
            children,
            close,
        } = tree
        {
            let expanded = expand_sequence(
                &TokenStream::from_trees(children),
                definitions,
                stack,
                editor,
            )?;
            output.push(TokenTree::Group {
                delimiter: *delimiter,
                open: open.clone(),
                children: expanded.trees().to_vec().into_boxed_slice(),
                close: close.clone(),
            });
            current += 1;
            continue;
        }
        let Some((name, call_span, delimiter, children, close)) = (match tree {
            TokenTree::Token(Token {
                kind: TokenKind::Identifier(name),
                span,
            }) => match (trees.get(current + 1), trees.get(current + 2)) {
                (
                    Some(TokenTree::Token(Token {
                        kind: TokenKind::Bang,
                        ..
                    })),
                    Some(TokenTree::Group {
                        delimiter,
                        children,
                        close,
                        ..
                    }),
                ) => Some((name.as_str(), *span, *delimiter, children, close)),
                _ => None,
            },
            _ => None,
        }) else {
            output.push(tree.clone());
            current += 1;
            continue;
        };
        let result = expand_call(
            name,
            call_span,
            delimiter,
            children,
            definitions,
            stack,
            editor,
        );
        match result {
            Ok(result) => output.extend(result.trees().iter().cloned()),
            Err(_) if editor => {
                // The invocation reference was recorded before expansion. An
                // unmatched macro arm has no known value until its input is complete.
                let end = close.span.end;
                output.push(TokenTree::Token(Token::new(
                    TokenKind::Identifier(String::new()),
                    Span::in_source(call_span.source, end, end),
                )));
            }
            Err(error) => return Err(error),
        }
        current += 3;
    }
    Ok(TokenStream::from_trees_owned(output))
}

fn expand_call(
    name: &str,
    call_span: Span,
    delimiter: Delimiter,
    children: &[TokenTree],
    definitions: &HashMap<String, MacroTemplate>,
    stack: &mut Vec<String>,
    editor: bool,
) -> Result<TokenStream, ParseError> {
    let definition = definitions
        .get(name)
        .ok_or_else(|| error(format!("unknown macro `{name}`"), call_span))?;
    if stack.len() >= MAX_EXPANSION_DEPTH {
        let mut chain = stack.join(" -> ");
        if !chain.is_empty() {
            chain.push_str(" -> ");
        }
        chain.push_str(name);
        return Err(error(
            format!("macro expansion exceeded {MAX_EXPANSION_DEPTH} levels: {chain}"),
            call_span,
        ));
    }
    if let Some(native) = definition.native
        && native.kind != BuiltinMacroKind::Forward
    {
        let mut substituted = expand_builtin(native, call_span, children)?;
        if delimiter == Delimiter::Brace
            && !matches!(
                substituted.trees(),
                [TokenTree::Group {
                    delimiter: Delimiter::Brace,
                    ..
                }]
            )
            && !matches!(
                substituted.trees().first(),
                Some(TokenTree::Token(Token {
                    kind: TokenKind::Match,
                    ..
                }))
            )
        {
            substituted = TokenStream::from_trees_owned(vec![group(
                Delimiter::Brace,
                substituted.trees().to_vec(),
            )]);
        }
        let substituted = fix_spans(substituted, call_span);
        stack.push(name.to_owned());
        let result = expand_sequence(&substituted, definitions, stack, editor);
        stack.pop();
        return result;
    }
    let input_stream = TokenStream::from_trees(children);
    if let Some(native) = definition.native {
        let arity = top_level_arguments(&input_stream).len();
        if !(native.min_arity..=native.max_arity).contains(&arity) {
            let expected = if native.max_arity == usize::MAX {
                format!("at least {}", native.min_arity)
            } else if native.min_arity == native.max_arity {
                native.min_arity.to_string()
            } else {
                format!("{}..={}", native.min_arity, native.max_arity)
            };
            return Err(error(
                format!("macro `{name}` expects {expected} argument(s), found {arity}"),
                call_span,
            ));
        }
        if let Some(index) = native.format
            && arity > 0
        {
            validate_format_invocation(name, &input_stream, call_span, index)?;
        }
    }
    let Some((arm, bindings)) = definition
        .arms
        .iter()
        .find_map(|arm| match_arm(&arm.matcher, &input_stream).map(|bindings| (arm, bindings)))
    else {
        if let [arm] = definition.arms.as_slice()
            && let Some(expected) = arm.legacy_arity
        {
            return Err(error(
                format!(
                    "macro `{name}` expects {expected} argument(s), but received {}",
                    top_level_argument_count(&input_stream)
                ),
                call_span,
            ));
        }
        return Err(error(
            format!("no matching branch for macro `{name}`"),
            call_span,
        ));
    };
    let mut substituted = expand_template(&arm.template, &bindings, None)?;
    if delimiter == Delimiter::Brace
        && definition
            .native
            .is_some_and(|native| native.kind == BuiltinMacroKind::Forward)
    {
        substituted = TokenStream::from_trees_owned(vec![group(
            Delimiter::Brace,
            substituted.trees().to_vec(),
        )]);
    }
    let substituted = fix_spans(substituted, call_span);
    stack.push(name.to_owned());
    let result = expand_sequence(&substituted, definitions, stack, editor);
    stack.pop();
    result
}

fn fix_spans(stream: TokenStream, span: Span) -> TokenStream {
    fn visit(tree: &mut TokenTree, span: Span) {
        match tree {
            TokenTree::Token(token) => {
                if token.span == Span::default() {
                    token.span = span
                }
            }
            TokenTree::Group {
                open,
                children,
                close,
                ..
            } => {
                if open.span == Span::default() {
                    open.span = span;
                }
                if close.span == Span::default() {
                    close.span = span;
                }
                for child in children.iter_mut() {
                    visit(child, span);
                }
            }
        }
    }
    let trees = stream
        .trees()
        .iter()
        .cloned()
        .map(|mut tree| {
            visit(&mut tree, span);
            tree
        })
        .collect();
    TokenStream::from_trees_owned(trees)
}

fn validate_format_invocation(
    name: &str,
    input_stream: &TokenStream,
    call_span: Span,
    index: usize,
) -> Result<(), ParseError> {
    let all_arguments = top_level_arguments(input_stream);
    let arguments = all_arguments
        .get(index..)
        .filter(|args| !args.is_empty())
        .ok_or_else(|| error("missing format string", call_span))?;
    validate_format_arguments(name, arguments, call_span, "first argument")
}

pub(super) fn validate_format_arguments(
    name: &str,
    arguments: &[TokenStream],
    call_span: Span,
    position_label: &str,
) -> Result<(), ParseError> {
    let [
        TokenTree::Token(Token {
            kind: TokenKind::String(format),
            span,
        }),
    ] = arguments[0].trees()
    else {
        return Err(error(
            format!("macro `{name}` requires a string literal as its {position_label}"),
            arguments[0].trees().first().map_or(call_span, tree_span),
        ));
    };
    let pieces = crate::format::parse_format_string(format).map_err(|e| error(e.message, *span))?;
    let value_count = arguments.len() - 1;
    let mut used = vec![false; value_count];
    for piece in pieces {
        let crate::format::FormatPiece::Placeholder { argument, .. } = piece else {
            continue;
        };
        let Some(slot) = used.get_mut(argument) else {
            return Err(error(
                format!(
                    "format placeholder references argument {argument}, but only {value_count} value argument(s) were supplied"
                ),
                *span,
            ));
        };
        *slot = true;
    }
    if let Some(unused) = used.iter().position(|used| !used) {
        return Err(error(
            format!("format argument {} is never used", unused + 1),
            arguments[unused + 1]
                .trees()
                .first()
                .map_or(call_span, tree_span),
        ));
    }
    Ok(())
}

fn top_level_arguments(stream: &TokenStream) -> Vec<TokenStream> {
    let mut arguments = Vec::new();
    let mut current = Vec::new();
    for tree in stream.trees() {
        if matches!(
            tree,
            TokenTree::Token(Token {
                kind: TokenKind::Comma,
                ..
            })
        ) {
            arguments.push(TokenStream::from_trees_owned(std::mem::take(&mut current)));
        } else {
            current.push(tree.clone());
        }
    }
    if !current.is_empty() || !arguments.is_empty() {
        arguments.push(TokenStream::from_trees_owned(current));
    }
    arguments
}

pub(super) fn tree_span(tree: &TokenTree) -> Span {
    match tree {
        TokenTree::Token(token) => token.span,
        TokenTree::Group { open, close, .. } => open.span.merge(close.span),
    }
}
