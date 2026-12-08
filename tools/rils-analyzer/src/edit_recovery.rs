//! Recover the current edit with original source ranges for all real tokens.
use super::*;
use rils_frontend::token::{Token, TokenKind as K};

pub(super) struct RecoveredDocument {
    pub(super) analysis: DocumentAnalysis,
    pub(super) tokens: Vec<Token>,
    pub(super) declarations: DeclarationTypeResolver,
}

impl Server {
    pub(super) fn editor_analysis<'a>(
        &self,
        document: &'a Document,
    ) -> Option<&'a DocumentAnalysis> {
        analysis(document).or_else(|| self.recovered_document(document).map(|view| &view.analysis))
    }

    pub(super) fn recovered_document<'a>(
        &self,
        document: &'a Document,
    ) -> Option<&'a RecoveredDocument> {
        let Err(FrontendError::Parse(_)) = &document.analysis else {
            return None;
        };
        document
            .editor
            .recovered
            .get_or_init(|| self.recover_document(document).map(Box::new))
            .as_deref()
    }

    fn recover_document(&self, document: &Document) -> Option<RecoveredDocument> {
        self.analyze_editor_tokens(document, document.tokens()?)
    }

    pub(super) fn analyze_editor_tokens(
        &self,
        document: &Document,
        original: &[Token],
    ) -> Option<RecoveredDocument> {
        let source = document.source_id;
        let tokens = close_unfinished_calls(&document.text, original);
        let capabilities = self
            .compilation
            .sources()
            .parse_capabilities(source)
            .unwrap_or(ParseCapabilities::USER);
        let program = rils_frontend::parser::parse_for_editor(
            parser_tokens(&tokens),
            source,
            &document.text,
            capabilities,
        )
        .ok()?;
        let exports = self.external_exports_for_source(source);
        let (mut analysis, declarations) = self.analyze_program(source, &program, &exports, false);
        analysis
            .symbols
            .retain(|s| !s.name.is_empty() && s.span.start < s.span.end);
        Some(RecoveredDocument {
            analysis,
            tokens,
            declarations,
        })
    }
}

fn is_macro_open(tokens: &[Token], index: usize) -> bool {
    index >= 2
        && tokens[index - 1].kind == K::Bang
        && matches!(tokens[index - 2].kind, K::Identifier(_))
}

fn is_call_open(tokens: &[Token], index: usize) -> bool {
    if index == 0 {
        return false;
    }
    match tokens[index].kind {
        K::LeftParen => match tokens[index - 1].kind {
            K::Identifier(_) => index < 2 || tokens[index - 2].kind != K::Fn,
            K::Bang => is_macro_open(tokens, index),
            K::RightParen | K::RightBracket | K::Greater => true,
            _ => false,
        },
        K::LeftBracket | K::LeftBrace => is_macro_open(tokens, index),
        _ => false,
    }
}

fn closing_delimiter(open: &K) -> K {
    match open {
        K::LeftBracket => K::RightBracket,
        K::LeftBrace => K::RightBrace,
        _ => K::RightParen,
    }
}

fn parser_tokens(tokens: &[Token]) -> Vec<Token> {
    // Keep a trailing argument comma for the editor's active parameter. The
    // strict parser accepts only complete arguments in this call.
    let mut input = Vec::with_capacity(tokens.len());
    let mut calls: Vec<Option<K>> = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            K::LeftParen => calls.push(is_call_open(tokens, i).then_some(K::RightParen)),
            K::LeftBracket => calls.push(is_macro_open(tokens, i).then_some(K::RightBracket)),
            K::LeftBrace => calls.push(is_macro_open(tokens, i).then_some(K::RightBrace)),
            K::RightParen | K::RightBracket | K::RightBrace
                if calls.pop().flatten() == Some(token.kind.clone())
                    && i > 0
                    && tokens[i - 1].kind == K::Comma =>
            {
                input.pop();
            }
            _ => {}
        }
        input.push(token.clone());
        // An empty identifier cannot name a source binding. It lets analysis
        // retain a receiver or parameter without inventing an operand's type.
        if missing_operand(&token.kind, tokens.get(i + 1).map(|t| &t.kind)) {
            let end = token.span.end;
            input.push(Token::new(
                K::Identifier(String::new()),
                Span::in_source(token.span.source, end, end),
            ));
        }
    }
    input
}

fn missing_operand(previous: &K, next: Option<&K>) -> bool {
    matches!(
        previous,
        K::Dot
            | K::Colon
            | K::ColonColon
            | K::Equal
            | K::Plus
            | K::Minus
            | K::Star
            | K::Slash
            | K::Percent
            | K::EqualEqual
            | K::BangEqual
            | K::GreaterEqual
            | K::LessEqual
            | K::AndAnd
            | K::OrOr
            | K::Ampersand
            | K::Bang
            | K::Mut
    ) && matches!(
        next,
        None | Some(
            K::RightParen
                | K::RightBracket
                | K::RightBrace
                | K::Semicolon
                | K::Comma
                | K::Let
                | K::Const
                | K::Static
                | K::Return
        )
    )
}

// Match the real delimiters first. Balanced multiline calls must keep all
// their arguments even if another call in the document is incomplete.
fn unmatched_calls(tokens: &[Token]) -> Vec<bool> {
    let mut unmatched = vec![false; tokens.len()];
    let mut stack = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let open = match token.kind {
            K::LeftBrace | K::LeftParen | K::LeftBracket => {
                stack.push(i);
                continue;
            }
            K::RightBrace => K::LeftBrace,
            K::RightParen => K::LeftParen,
            K::RightBracket => K::LeftBracket,
            _ => continue,
        };
        while let Some(index) = stack.pop() {
            if tokens[index].kind == open {
                break;
            }
            unmatched[index] = is_call_open(tokens, index);
        }
    }
    for index in stack {
        unmatched[index] = is_call_open(tokens, index);
    }
    unmatched
}

fn indent(text: &str, at: usize) -> usize {
    let line = text[..at].rsplit('\n').next().unwrap_or_default();
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

fn close_unfinished_calls(text: &str, tokens: &[Token]) -> Vec<Token> {
    let unmatched = unmatched_calls(tokens);
    let mut output = Vec::with_capacity(tokens.len());
    let mut stack: Vec<usize> = Vec::new();
    let mut previous_end = 0;
    for (i, next) in tokens.iter().map(Some).chain([None]).enumerate() {
        let mut closed = false;
        let end = next.map_or(text.len(), |t| t.span.start);
        let newline = text[previous_end..end]
            .rfind('\n')
            .map(|n| previous_end + n);
        let boundary = if next.is_some() {
            newline.unwrap_or(end)
        } else {
            end
        };
        while let Some(&open) = stack.last() {
            if !unmatched[open] {
                break;
            }
            let terminates = next.is_none_or(|token| {
                matches!(token.kind, K::Semicolon | K::RightBrace | K::RightBracket)
                    || newline.is_some()
                        && (indent(text, end) <= indent(text, tokens[open].span.start)
                            || matches!(token.kind, K::Let | K::Const | K::Static | K::Return))
            });
            if !terminates {
                break;
            }
            let span = Span::in_source(tokens[open].span.source, boundary, boundary);
            output.push(Token::new(closing_delimiter(&tokens[open].kind), span));
            stack.pop();
            closed = true;
        }
        let Some(token) = next else { break };
        if closed
            && !matches!(
                token.kind,
                K::Semicolon | K::RightBrace | K::RightBracket | K::RightParen | K::Comma
            )
            && stack.last().is_none_or(|&i| tokens[i].kind == K::LeftBrace)
        {
            output.push(Token::new(
                K::Semicolon,
                Span::in_source(token.span.source, boundary, boundary),
            ));
        }
        match token.kind {
            K::LeftParen | K::LeftBracket | K::LeftBrace => stack.push(i),
            K::RightParen | K::RightBracket | K::RightBrace => {
                stack.pop();
            }
            _ => {}
        }
        previous_end = token.span.end;
        output.push(token.clone());
    }
    output
}
