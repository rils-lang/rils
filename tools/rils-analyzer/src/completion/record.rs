use super::*;
use rils_frontend::token::{Token, TokenKind as K};

pub(super) struct RecordSlot {
    pub owner: String,
    pub owner_offset: usize,
    pub used: HashSet<String>,
    pub open: usize,
    pub close: Option<usize>,
}

impl RecordSlot {
    /// Inspect direct children of the nearest brace. Commas inside calls,
    /// tuples, arrays and nested constructors belong to those expressions.
    pub fn at(tokens: &[Token], offset: usize, prefix: &str) -> Option<Self> {
        let start = offset - prefix.len();
        let cursor = tokens.partition_point(|t| t.span.start < start);
        if !prefix.is_empty()
            && !matches!(&tokens.get(cursor)?.kind, K::Identifier(name) if name.starts_with(prefix))
        {
            return None;
        }
        let previous = cursor.checked_sub(1)?;
        if !matches!(tokens[previous].kind, K::LeftBrace | K::Comma) {
            return None;
        }
        let mut depth = 0;
        let open = (0..=previous)
            .rev()
            .find(|&index| match tokens[index].kind {
                K::RightParen | K::RightBracket | K::RightBrace => {
                    depth += 1;
                    false
                }
                K::LeftParen | K::LeftBracket | K::LeftBrace if depth > 0 => {
                    depth -= 1;
                    false
                }
                K::LeftParen | K::LeftBracket | K::LeftBrace => true,
                _ => false,
            })?;
        if tokens[open].kind != K::LeftBrace {
            return None;
        }
        let mut first = open.checked_sub(1)?;
        let K::Identifier(last) = &tokens[first].kind else {
            return None;
        };
        let mut path = vec![last.as_str()];
        while first >= 2 && tokens[first - 1].kind == K::ColonColon {
            let segment = match &tokens[first - 2].kind {
                K::Identifier(name) => name.as_str(),
                K::Crate => "crate",
                K::Super => "super",
                _ => return None,
            };
            path.push(segment);
            first -= 2;
        }
        if first > 0
            && matches!(
                tokens[first - 1].kind,
                K::Struct
                    | K::Enum
                    | K::Trait
                    | K::Impl
                    | K::Mod
                    | K::For
                    | K::If
                    | K::While
                    | K::Match
                    | K::In
                    | K::Arrow
                    | K::Use
            )
        {
            return None;
        }
        path.reverse();
        let mut used = HashSet::new();
        let mut close = None;
        let mut field_start = true;
        for (i, token) in tokens.iter().enumerate().skip(open + 1) {
            if depth == 0 {
                if token.kind == K::RightBrace {
                    close = Some(i);
                    break;
                }
                if matches!(
                    token.kind,
                    K::Semicolon | K::Let | K::RightParen | K::RightBracket
                ) {
                    break;
                }
                if field_start
                    && (i != cursor || token.span.start > offset)
                    && let K::Identifier(name) = &token.kind
                    && tokens.get(i + 1).is_some_and(|next| next.kind == K::Colon)
                {
                    used.insert(name.clone());
                }
                field_start = token.kind == K::Comma;
            }
            match token.kind {
                K::LeftParen | K::LeftBracket | K::LeftBrace => depth += 1,
                K::RightParen | K::RightBracket | K::RightBrace => depth -= 1,
                _ => {}
            }
        }
        Some(Self {
            owner: path.join("::"),
            owner_offset: tokens[first].span.start,
            open,
            close,
            used,
        })
    }
}

/// Analyze the current edit when the ordinary editor view could not be parsed.
/// First omit only the incomplete field list, preserving later declarations.
/// At a broken suffix, close the scopes around the cursor for lexical lookup.
pub(super) fn recover(
    server: &Server,
    document: &Document,
    tokens: &[Token],
    offset: usize,
    record: Option<&RecordSlot>,
) -> Option<edit_recovery::RecoveredDocument> {
    let cursor = tokens.partition_point(|token| token.span.start < offset);
    if let Some(record) = record {
        let end = record.close.map_or(cursor, |close| close + 1);
        let mut edited = tokens[..record.open].to_vec();
        edited.extend_from_slice(&tokens[end..]);
        if let Some(view) = server.analyze_editor_tokens(document, &edited) {
            return Some(view);
        }
        // A single right brace may actually close the enclosing function or module.
        if let Some(close) = record.close {
            edited.insert(record.open, tokens[close].clone());
            if let Some(view) = server.analyze_editor_tokens(document, &edited) {
                return Some(view);
            }
        }
    }
    let end = record.map_or(cursor, |record| record.open);
    let mut prefix = tokens[..end].to_vec();
    let mut closers = Vec::new();
    for token in &prefix {
        match token.kind {
            K::LeftBrace => closers.push(K::RightBrace),
            K::LeftBracket => closers.push(K::RightBracket),
            K::LeftParen => closers.push(K::RightParen),
            K::RightParen | K::RightBrace | K::RightBracket
                if closers.last() == Some(&token.kind) =>
            {
                closers.pop();
            }
            _ => {}
        }
    }
    let end_span = Span::in_source(document.source_id, offset, offset);
    prefix.extend(
        closers
            .into_iter()
            .rev()
            .map(|kind| Token::new(kind, end_span)),
    );
    server.analyze_editor_tokens(document, &prefix)
}
