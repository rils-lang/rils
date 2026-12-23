use super::*;
use crate::{
    cursor::TokenStream,
    token_tree::{Delimiter, TokenTree},
};

const MACRO_LEFT: &str = "#rils_macro_left";
const MACRO_RIGHT: &str = "#rils_macro_right";
const MACRO_ELEM: &str = "#rils_macro_elem";
const MACRO_COUNT: &str = "#rils_macro_count";
const MACRO_VEC: &str = "#rils_macro_vec";
const MACRO_INDEX: &str = "#rils_macro_index";
const NATIVE_ASSERT: &str = "#rils_native_assert";
const NATIVE_FORMAT: &str = "#rils_native_format";

pub(super) fn expand_builtin(
    native: NativeMacroDefinition,
    call_span: Span,
    children: &[TokenTree],
) -> Result<TokenStream, ParseError> {
    match native.kind {
        BuiltinMacroKind::Vec => expand_vec(call_span, children),
        BuiltinMacroKind::Matches => expand_matches(call_span, children),
        BuiltinMacroKind::AssertEq => {
            expand_assert_comparison(native.name, true, call_span, children)
        }
        BuiltinMacroKind::AssertNe => {
            expand_assert_comparison(native.name, false, call_span, children)
        }
        BuiltinMacroKind::Forward => unreachable!("forwarding macros expand through templates"),
    }
}

fn expand_vec(call_span: Span, children: &[TokenTree]) -> Result<TokenStream, ParseError> {
    if children.is_empty() {
        let mut out = path_tokens(&["core", "collections", "Vec", "new"]);
        out.push(group(Delimiter::Parenthesis, Vec::new()));
        return Ok(TokenStream::from_trees_owned(out));
    }

    let mut semicolons = children.iter().enumerate().filter_map(|(index, tree)| {
        matches!(
            tree,
            TokenTree::Token(Token {
                kind: TokenKind::Semicolon,
                ..
            })
        )
        .then_some((index, tree_span(tree)))
    });
    if let Some((semi_index, semi_span)) = semicolons.next() {
        if let Some((_, extra_span)) = semicolons.next() {
            return Err(error("expected at most one `;` in `vec!`", extra_span));
        }
        let elem = &children[..semi_index];
        let count = &children[semi_index + 1..];
        if elem.is_empty() {
            return Err(error(
                "expected element expression before `;` in `vec!`",
                semi_span,
            ));
        }
        if count.is_empty() {
            return Err(error(
                "expected length expression after `;` in `vec!`",
                semi_span,
            ));
        }
        if let Some(comma_span) = first_top_level_comma(elem) {
            return Err(error(
                "unexpected `,` before `;` in `vec![value; count]`",
                comma_span,
            ));
        }
        if let Some(comma_span) = first_top_level_comma(count) {
            return Err(error(
                "unexpected `,` after `;` in `vec![value; count]`",
                comma_span,
            ));
        }
        return Ok(TokenStream::from_trees_owned(vec![build_vec_repeat(
            elem, count,
        )]));
    }

    let elements = split_comma_arguments(children, true, "vec", call_span)?;
    let mut array_items = Vec::new();
    for (index, element) in elements.iter().enumerate() {
        if index > 0 {
            array_items.push(tok(TokenKind::Comma));
        }
        array_items.extend(element.iter().cloned());
    }
    let mut out = path_tokens(&["core", "collections", "Vec", "from"]);
    out.push(group(
        Delimiter::Parenthesis,
        vec![group(Delimiter::Bracket, array_items)],
    ));
    Ok(TokenStream::from_trees_owned(out))
}

fn build_vec_repeat(elem: &[TokenTree], count: &[TokenTree]) -> TokenTree {
    // {
    //     let #rils_macro_elem = (<elem>);
    //     let #rils_macro_count: usize = (<count>);
    //     let mut #rils_macro_vec = core::collections::Vec::new();
    //     if #rils_macro_count > 0usize {
    //         let mut #rils_macro_index: usize = 1usize;
    //         while #rils_macro_index < #rils_macro_count {
    //             #rils_macro_vec.push(core::clone::Clone::clone(&#rils_macro_elem));
    //             #rils_macro_index = #rils_macro_index + 1usize;
    //         }
    //         #rils_macro_vec.push(#rils_macro_elem);
    //     }
    //     #rils_macro_vec
    // }
    let mut clone_call = path_tokens(&["core", "clone", "Clone", "clone"]);
    clone_call.push(group(
        Delimiter::Parenthesis,
        vec![tok(TokenKind::Ampersand), ident(MACRO_ELEM)],
    ));

    let while_body = vec![
        ident(MACRO_VEC),
        tok(TokenKind::Dot),
        ident("push"),
        group(Delimiter::Parenthesis, clone_call),
        tok(TokenKind::Semicolon),
        ident(MACRO_INDEX),
        tok(TokenKind::Equal),
        ident(MACRO_INDEX),
        tok(TokenKind::Plus),
        tok(TokenKind::Usize(1)),
        tok(TokenKind::Semicolon),
    ];

    let if_body = vec![
        tok(TokenKind::Let),
        tok(TokenKind::Mut),
        ident(MACRO_INDEX),
        tok(TokenKind::Colon),
        ident("usize"),
        tok(TokenKind::Equal),
        tok(TokenKind::Usize(1)),
        tok(TokenKind::Semicolon),
        tok(TokenKind::While),
        ident(MACRO_INDEX),
        tok(TokenKind::Less),
        ident(MACRO_COUNT),
        group(Delimiter::Brace, while_body),
        ident(MACRO_VEC),
        tok(TokenKind::Dot),
        ident("push"),
        group(Delimiter::Parenthesis, vec![ident(MACRO_ELEM)]),
        tok(TokenKind::Semicolon),
    ];

    let mut body = vec![
        tok(TokenKind::Let),
        ident(MACRO_ELEM),
        tok(TokenKind::Equal),
        group(Delimiter::Parenthesis, elem.to_vec()),
        tok(TokenKind::Semicolon),
        tok(TokenKind::Let),
        ident(MACRO_COUNT),
        tok(TokenKind::Colon),
        ident("usize"),
        tok(TokenKind::Equal),
        group(Delimiter::Parenthesis, count.to_vec()),
        tok(TokenKind::Semicolon),
        tok(TokenKind::Let),
        tok(TokenKind::Mut),
        ident(MACRO_VEC),
        tok(TokenKind::Equal),
    ];
    body.extend(path_tokens(&["core", "collections", "Vec", "new"]));
    body.push(group(Delimiter::Parenthesis, Vec::new()));
    body.push(tok(TokenKind::Semicolon));
    body.extend([
        tok(TokenKind::If),
        ident(MACRO_COUNT),
        tok(TokenKind::Greater),
        tok(TokenKind::Usize(0)),
        group(Delimiter::Brace, if_body),
        ident(MACRO_VEC),
    ]);
    group(Delimiter::Brace, body)
}

fn expand_matches(call_span: Span, children: &[TokenTree]) -> Result<TokenStream, ParseError> {
    let args = split_comma_arguments(children, true, "matches", call_span)?;
    if args.len() != 2 {
        return Err(error(
            format!(
                "macro `matches` expects `(expr, pattern)` or `(expr, pattern if guard)`, found {} argument(s)",
                args.len()
            ),
            call_span,
        ));
    }
    let expr = args[0];
    let pat_and_guard = args[1];

    let mut arms = Vec::new();
    if let Some(if_index) = pat_and_guard.iter().position(|tree| {
        matches!(
            tree,
            TokenTree::Token(Token {
                kind: TokenKind::If,
                ..
            })
        )
    }) {
        let if_span = tree_span(&pat_and_guard[if_index]);
        let pat = &pat_and_guard[..if_index];
        let guard = &pat_and_guard[if_index + 1..];
        if pat.is_empty() {
            return Err(error(
                "expected pattern before `if` guard in `matches!`",
                if_span,
            ));
        }
        if guard.is_empty() {
            return Err(error(
                "expected guard expression after `if` in `matches!`",
                if_span,
            ));
        }
        arms.extend(pat.iter().cloned());
        arms.push(pat_and_guard[if_index].clone());
        arms.extend(guard.iter().cloned());
    } else {
        arms.extend(pat_and_guard.iter().cloned());
    }
    arms.extend([
        tok(TokenKind::FatArrow),
        tok(TokenKind::True),
        tok(TokenKind::Comma),
        ident("_"),
        tok(TokenKind::FatArrow),
        tok(TokenKind::False),
        tok(TokenKind::Comma),
    ]);

    Ok(TokenStream::from_trees_owned(vec![
        tok(TokenKind::Match),
        group(Delimiter::Parenthesis, expr.to_vec()),
        group(Delimiter::Brace, arms),
    ]))
}

fn expand_assert_comparison(
    name: &str,
    expect_equal: bool,
    call_span: Span,
    children: &[TokenTree],
) -> Result<TokenStream, ParseError> {
    let args = split_comma_arguments(children, true, name, call_span)?;
    if args.len() < 2 {
        return Err(error(
            format!(
                "macro `{name}` expects at least 2 argument(s), found {}",
                args.len()
            ),
            call_span,
        ));
    }
    let left = args[0];
    let right = args[1];
    let extra = &args[2..];

    let message_expr = if extra.is_empty() {
        let template = if expect_equal {
            "assertion `left == right` failed\n  left: {:?}\n right: {:?}"
        } else {
            "assertion `left != right` failed\n  left: {:?}\n right: {:?}"
        };
        vec![
            ident(NATIVE_FORMAT),
            group(
                Delimiter::Parenthesis,
                vec![
                    tok(TokenKind::String(template.to_owned())),
                    tok(TokenKind::Comma),
                    tok(TokenKind::Star),
                    ident(MACRO_LEFT),
                    tok(TokenKind::Comma),
                    tok(TokenKind::Star),
                    ident(MACRO_RIGHT),
                ],
            ),
        ]
    } else {
        let extra_streams = extra
            .iter()
            .map(|slice| TokenStream::from_trees(slice))
            .collect::<Vec<_>>();
        validate_format_arguments(name, &extra_streams, call_span, "format message argument")?;

        let mut custom_args = Vec::new();
        for (index, arg) in extra.iter().enumerate() {
            if index > 0 {
                custom_args.push(tok(TokenKind::Comma));
            }
            custom_args.extend(arg.iter().cloned());
        }
        let template = if expect_equal {
            "assertion `left == right` failed: {}\n  left: {:?}\n right: {:?}"
        } else {
            "assertion `left != right` failed: {}\n  left: {:?}\n right: {:?}"
        };
        let outer_args = vec![
            tok(TokenKind::String(template.to_owned())),
            tok(TokenKind::Comma),
            ident(NATIVE_FORMAT),
            group(Delimiter::Parenthesis, custom_args),
            tok(TokenKind::Comma),
            tok(TokenKind::Star),
            ident(MACRO_LEFT),
            tok(TokenKind::Comma),
            tok(TokenKind::Star),
            ident(MACRO_RIGHT),
        ];
        vec![
            ident(NATIVE_FORMAT),
            group(Delimiter::Parenthesis, outer_args),
        ]
    };

    let eq_expr = vec![
        tok(TokenKind::Star),
        ident(MACRO_LEFT),
        tok(TokenKind::EqualEqual),
        tok(TokenKind::Star),
        ident(MACRO_RIGHT),
    ];
    let condition = if expect_equal {
        vec![tok(TokenKind::Bang), group(Delimiter::Parenthesis, eq_expr)]
    } else {
        eq_expr
    };

    let mut assert_args = vec![tok(TokenKind::False), tok(TokenKind::Comma)];
    assert_args.extend(message_expr);
    let if_body = vec![
        ident(NATIVE_ASSERT),
        group(Delimiter::Parenthesis, assert_args),
        tok(TokenKind::Semicolon),
    ];

    let mut block = vec![
        tok(TokenKind::Let),
        ident(MACRO_LEFT),
        tok(TokenKind::Equal),
        tok(TokenKind::Ampersand),
        group(Delimiter::Parenthesis, left.to_vec()),
        tok(TokenKind::Semicolon),
        tok(TokenKind::Let),
        ident(MACRO_RIGHT),
        tok(TokenKind::Equal),
        tok(TokenKind::Ampersand),
        group(Delimiter::Parenthesis, right.to_vec()),
        tok(TokenKind::Semicolon),
        tok(TokenKind::If),
    ];
    block.extend(condition);
    block.push(group(Delimiter::Brace, if_body));

    Ok(TokenStream::from_trees_owned(vec![group(
        Delimiter::Brace,
        block,
    )]))
}

fn split_comma_arguments<'a>(
    children: &'a [TokenTree],
    allow_trailing_comma: bool,
    macro_name: &str,
    call_span: Span,
) -> Result<Vec<&'a [TokenTree]>, ParseError> {
    if children.is_empty() {
        return Ok(Vec::new());
    }
    let mut parts = Vec::new();
    let mut start = 0usize;
    for (index, tree) in children.iter().enumerate() {
        if matches!(
            tree,
            TokenTree::Token(Token {
                kind: TokenKind::Comma,
                ..
            })
        ) {
            let slice = &children[start..index];
            if slice.is_empty() {
                return Err(error(
                    format!("expected argument before `,` in `{macro_name}!`"),
                    tree_span(tree),
                ));
            }
            parts.push(slice);
            start = index + 1;
        }
    }
    let tail = &children[start..];
    if tail.is_empty() {
        if !allow_trailing_comma || parts.is_empty() {
            return Err(error(
                format!("unexpected trailing `,` in `{macro_name}!`"),
                children.last().map_or(call_span, tree_span),
            ));
        }
    } else {
        parts.push(tail);
    }
    Ok(parts)
}

fn first_top_level_comma(trees: &[TokenTree]) -> Option<Span> {
    trees.iter().find_map(|tree| {
        matches!(
            tree,
            TokenTree::Token(Token {
                kind: TokenKind::Comma,
                ..
            })
        )
        .then(|| tree_span(tree))
    })
}

fn tok(kind: TokenKind) -> TokenTree {
    TokenTree::Token(Token::new(kind, Span::default()))
}

fn ident(name: &str) -> TokenTree {
    tok(TokenKind::Identifier(name.to_owned()))
}

fn path_tokens(segments: &[&str]) -> Vec<TokenTree> {
    let mut out = Vec::with_capacity(segments.len() * 2);
    for (index, segment) in segments.iter().enumerate() {
        if index > 0 {
            out.push(tok(TokenKind::ColonColon));
        }
        out.push(ident(segment));
    }
    out
}

pub(super) fn group(delimiter: Delimiter, children: Vec<TokenTree>) -> TokenTree {
    let (open, close) = match delimiter {
        Delimiter::Parenthesis => (TokenKind::LeftParen, TokenKind::RightParen),
        Delimiter::Bracket => (TokenKind::LeftBracket, TokenKind::RightBracket),
        Delimiter::Brace => (TokenKind::LeftBrace, TokenKind::RightBrace),
    };
    TokenTree::Group {
        delimiter,
        open: Token::new(open, Span::default()),
        children: children.into_boxed_slice(),
        close: Token::new(close, Span::default()),
    }
}
