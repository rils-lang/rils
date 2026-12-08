use std::collections::{HashMap, HashSet};

mod builtins;
mod definition;
mod expansion;
mod matcher;
mod support;
mod template;

use builtins::*;
use definition::*;
use expansion::*;
use matcher::*;
use support::*;
use template::*;

use crate::{
    ast::MacroSymbol,
    cursor::TokenStream,
    parser::{ParseError, is_expression_fragment_stream},
    source::Span,
    token::{Token, TokenKind},
};

const MAX_EXPANSION_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinMacroKind {
    /// Forwards arguments to a hidden native entry function (`target`).
    Forward,
    /// Expands `vec![]`, `vec![a, b, ...]`, or `vec![value; count]`.
    Vec,
    /// Expands `matches!(expr, pat)` or `matches!(expr, pat if guard)`.
    Matches,
    /// Expands `assert_eq!(left, right)` or `assert_eq!(left, right, fmt, args...)`.
    AssertEq,
    /// Expands `assert_ne!(left, right)` or `assert_ne!(left, right, fmt, args...)`.
    AssertNe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeMacroDefinition {
    pub name: &'static str,
    pub target: &'static str,
    pub kind: BuiltinMacroKind,
    pub min_arity: usize,
    pub max_arity: usize,
    pub format: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FragmentKind {
    Expr,
    Lit,
    Ident,
    Tokens,
}

#[derive(Clone, Debug)]
enum MatcherElement {
    Token(TokenKind),
    Group {
        delimiter: crate::token_tree::Delimiter,
        elements: Vec<MatcherElement>,
    },
    Capture {
        name: String,
        kind: FragmentKind,
    },
    Repeat {
        elements: Vec<MatcherElement>,
        separator: Option<TokenKind>,
        one_or_more: bool,
    },
}

#[derive(Clone, Debug)]
struct MacroArm {
    matcher: Vec<MatcherElement>,
    template: TokenStream,
    legacy_arity: Option<usize>,
}

#[derive(Clone, Debug)]
struct MacroTemplate {
    native: Option<NativeMacroDefinition>,
    arms: Vec<MacroArm>,
}

struct CollectedMacros {
    tokens: TokenStream,
    definitions: HashMap<String, MacroTemplate>,
    symbols: Vec<MacroSymbol>,
}

#[derive(Clone, Debug, Default)]
struct Bindings {
    single: HashMap<String, TokenStream>,
    repeated: HashMap<String, Vec<TokenStream>>,
}

#[derive(Debug)]
pub(crate) struct MacroExpansion {
    pub tokens: Vec<Token>,
    pub macros: Vec<MacroSymbol>,
}

pub(crate) fn expand(
    tokens: Vec<Token>,
    native_macros: &[NativeMacroDefinition],
    editor: bool,
) -> Result<MacroExpansion, ParseError> {
    let input_stream = TokenStream::new(tokens.clone()).map_err(|span| ParseError {
        message: "expected closing delimiter".into(),
        span,
    })?;
    let references = invocation_references(&input_stream);
    let CollectedMacros {
        tokens,
        definitions,
        symbols: mut macros,
    } = collect_definitions(tokens, native_macros)?;
    for definition in &mut macros {
        definition.references = references
            .get(&definition.name)
            .cloned()
            .unwrap_or_default();
    }

    for declaration in native_macros {
        if let Some(spans) = references.get(declaration.name) {
            macros.push(MacroSymbol {
                name: declaration.name.to_owned(),
                name_span: None,
                references: spans.clone(),
            });
        }
    }
    let mut stack = Vec::new();
    let expanded = expand_sequence(&tokens, &definitions, &mut stack, editor)?;
    Ok(MacroExpansion {
        tokens: expanded.to_tokens(),
        macros,
    })
}

#[cfg(test)]
#[path = "../tests/unit/macros.rs"]
mod tests;
