use crate::{
    source::{SourceId, Span},
    token::{Token, TokenKind},
};

mod literals;

#[derive(Clone, Debug, PartialEq)]
pub struct LexError {
    pub message: String,
    pub span: Span,
}

pub fn lex(source: &str) -> Result<Vec<Token>, LexError> {
    lex_with_source_id(source, SourceId::UNKNOWN)
}

pub fn lex_with_source_id(source: &str, source_id: SourceId) -> Result<Vec<Token>, LexError> {
    Lexer::new(source, source_id).scan_tokens()
}

struct Lexer<'a> {
    source: &'a str,
    source_id: SourceId,
    start: usize,
    current: usize,
    tokens: Vec<Token>,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str, source_id: SourceId) -> Self {
        Self {
            source,
            source_id,
            start: 0,
            current: 0,
            tokens: Vec::new(),
        }
    }

    fn scan_tokens(mut self) -> Result<Vec<Token>, LexError> {
        while !self.is_at_end() {
            self.start = self.current;
            self.scan_token()?;
        }
        Ok(self.tokens)
    }

    fn span(&self, start: usize, end: usize) -> Span {
        Span::in_source(self.source_id, start, end)
    }

    fn scan_token(&mut self) -> Result<(), LexError> {
        let ch = self.advance().expect("not at end");
        match ch {
            '(' => self.add(TokenKind::LeftParen),
            ')' => self.add(TokenKind::RightParen),
            '{' => self.add(TokenKind::LeftBrace),
            '}' => self.add(TokenKind::RightBrace),
            '[' => self.add(TokenKind::LeftBracket),
            ']' => self.add(TokenKind::RightBracket),
            ',' => self.add(TokenKind::Comma),
            ':' => {
                let kind = if self.take(':') {
                    TokenKind::ColonColon
                } else {
                    TokenKind::Colon
                };
                self.add(kind);
            }
            '.' => {
                let kind = if self.take('.') {
                    TokenKind::DotDot
                } else {
                    TokenKind::Dot
                };
                self.add(kind);
            }
            ';' => self.add(TokenKind::Semicolon),
            '+' => self.add(TokenKind::Plus),
            '*' => self.add(TokenKind::Star),
            '%' => self.add(TokenKind::Percent),
            '$' => self.add(TokenKind::Dollar),
            '#' => self.add(TokenKind::Hash),
            '-' => {
                let kind = if self.take('>') {
                    TokenKind::Arrow
                } else {
                    TokenKind::Minus
                };
                self.add(kind);
            }
            '!' => {
                let kind = if self.take('=') {
                    TokenKind::BangEqual
                } else {
                    TokenKind::Bang
                };
                self.add(kind);
            }
            '?' => self.add(TokenKind::Question),
            '=' => {
                let kind = if self.take('>') {
                    TokenKind::FatArrow
                } else if self.take('=') {
                    TokenKind::EqualEqual
                } else {
                    TokenKind::Equal
                };
                self.add(kind);
            }
            '<' => {
                let kind = if self.take('=') {
                    TokenKind::LessEqual
                } else {
                    TokenKind::Less
                };
                self.add(kind);
            }
            '>' => {
                let kind = if self.take('=') {
                    TokenKind::GreaterEqual
                } else {
                    TokenKind::Greater
                };
                self.add(kind);
            }
            '&' => {
                let kind = if self.take('&') {
                    TokenKind::AndAnd
                } else {
                    TokenKind::Ampersand
                };
                self.add(kind);
            }
            '|' => {
                let kind = if self.take('|') {
                    TokenKind::OrOr
                } else {
                    TokenKind::Pipe
                };
                self.add(kind);
            }
            '^' => self.add(TokenKind::Caret),
            '@' => self.add(TokenKind::At),
            '/' if self.take('/') => {
                while self.peek().is_some_and(|next| next != '\n') {
                    self.advance();
                }
            }
            '/' => self.add(TokenKind::Slash),
            ' ' | '\r' | '\t' | '\n' => {}
            '"' => self.string()?,
            '\'' => self.character()?,
            'r' => {
                if let Some(hashes) = self.raw_string_hashes() {
                    self.raw_string(hashes)?;
                } else {
                    self.identifier();
                }
            }
            ch if ch.is_ascii_digit() => self.number(ch)?,
            ch if is_identifier_start(ch) => self.identifier(),
            _ => {
                return Err(self.error(format!("unexpected character `{ch}`")));
            }
        }
        Ok(())
    }

    fn number(&mut self, first: char) -> Result<(), LexError> {
        let (radix, radix_name) = if first == '0' {
            match self.peek() {
                Some('b' | 'B') => {
                    self.advance();
                    (2u32, "binary")
                }
                Some('o' | 'O') => {
                    self.advance();
                    (8u32, "octal")
                }
                Some('x' | 'X') => {
                    self.advance();
                    (16u32, "hexadecimal")
                }
                _ => (10u32, "decimal"),
            }
        } else {
            (10u32, "decimal")
        };

        let mut digits = String::new();
        if radix == 10 {
            digits.push(first);
        }
        while let Some(ch) = self.peek() {
            if ch == '_' {
                self.advance();
            } else if ch.is_digit(radix) {
                digits.push(ch);
                self.advance();
            } else {
                break;
            }
        }

        if radix < 10
            && let Some(bad) = self.peek().filter(|ch| ch.is_ascii_digit())
        {
            while self.peek().is_some_and(is_identifier_continue) {
                self.advance();
            }
            return Err(self.error(format!("invalid digit `{bad}` in {radix_name} literal")));
        }

        let is_float =
            self.peek() == Some('.') && self.peek_next().is_some_and(|next| next.is_ascii_digit());
        if is_float {
            if radix != 10 {
                self.advance();
                while self.peek().is_some_and(is_identifier_continue) {
                    self.advance();
                }
                return Err(self.error(format!("{radix_name} float literals are not supported")));
            }
            digits.push('.');
            self.advance();
            while let Some(ch) = self.peek() {
                if ch == '_' {
                    self.advance();
                } else if ch.is_ascii_digit() {
                    digits.push(ch);
                    self.advance();
                } else {
                    break;
                }
            }
        }

        let number_end = self.current;
        while self.peek().is_some_and(is_identifier_continue) {
            self.advance();
        }
        let raw_suffix = &self.source[number_end..self.current];
        if radix != 10 && digits.is_empty() {
            return Err(self.error(format!("no valid digits found for {radix_name} literal")));
        }
        let suffix = match raw_suffix.strip_prefix('_') {
            Some("") | None => raw_suffix,
            Some(suffix) => suffix,
        };
        let invalid = || self.error(format!("invalid numeric literal suffix `{raw_suffix}`"));
        let kind = match (is_float, suffix) {
            (true, "") => TokenKind::Float(
                digits
                    .parse()
                    .map_err(|_| self.error("invalid f64 literal".into()))?,
            ),
            (true, "f64") => TokenKind::F64(
                digits
                    .parse()
                    .map_err(|_| self.error("invalid f64 literal".into()))?,
            ),
            (true, "f32") => TokenKind::F32(
                digits
                    .parse()
                    .map_err(|_| self.error("invalid f32 literal".into()))?,
            ),
            (false, "f64") => {
                if radix != 10 {
                    return Err(
                        self.error(format!("{radix_name} float literals are not supported"))
                    );
                }
                TokenKind::F64(
                    digits
                        .parse()
                        .map_err(|_| self.error("invalid f64 literal".into()))?,
                )
            }
            (false, "f32") => {
                if radix != 10 {
                    return Err(
                        self.error(format!("{radix_name} float literals are not supported"))
                    );
                }
                TokenKind::F32(
                    digits
                        .parse()
                        .map_err(|_| self.error("invalid f32 literal".into()))?,
                )
            }
            (false, "") => {
                let magnitude = u128::from_str_radix(&digits, radix)
                    .map_err(|_| self.error("integer literal is out of range".into()))?;
                if let Ok(value) = i128::try_from(magnitude) {
                    TokenKind::Integer(value)
                } else if magnitude == i128::MIN.unsigned_abs() {
                    TokenKind::SignedMinMagnitude(None)
                } else {
                    return Err(self.error("integer literal is out of range".into()));
                }
            }
            (false, "i8") => self.signed_integer_token(
                &digits,
                radix,
                crate::types::IntegerType::I8,
                i8::MIN.unsigned_abs() as u128,
                TokenKind::I8,
            )?,
            (false, "i16") => self.signed_integer_token(
                &digits,
                radix,
                crate::types::IntegerType::I16,
                i16::MIN.unsigned_abs() as u128,
                TokenKind::I16,
            )?,
            (false, "i32") => self.signed_integer_token(
                &digits,
                radix,
                crate::types::IntegerType::I32,
                i32::MIN.unsigned_abs() as u128,
                TokenKind::I32,
            )?,
            (false, "i64") => self.signed_integer_token(
                &digits,
                radix,
                crate::types::IntegerType::I64,
                i64::MIN.unsigned_abs() as u128,
                TokenKind::I64,
            )?,
            (false, "i128") => self.signed_integer_token(
                &digits,
                radix,
                crate::types::IntegerType::I128,
                i128::MIN.unsigned_abs(),
                TokenKind::I128,
            )?,
            (false, "isize") => self.signed_integer_token(
                &digits,
                radix,
                crate::types::IntegerType::Isize,
                isize::MIN.unsigned_abs() as u128,
                TokenKind::Isize,
            )?,
            (false, "u8") => self.unsigned_integer_token(&digits, radix, TokenKind::U8, invalid)?,
            (false, "u16") => {
                self.unsigned_integer_token(&digits, radix, TokenKind::U16, invalid)?
            }
            (false, "u32") => {
                self.unsigned_integer_token(&digits, radix, TokenKind::U32, invalid)?
            }
            (false, "u64") => {
                self.unsigned_integer_token(&digits, radix, TokenKind::U64, invalid)?
            }
            (false, "u128") => {
                self.unsigned_integer_token(&digits, radix, TokenKind::U128, invalid)?
            }
            (false, "usize") => {
                self.unsigned_integer_token(&digits, radix, TokenKind::Usize, invalid)?
            }
            _ => return Err(invalid()),
        };
        self.add(kind);
        Ok(())
    }

    fn signed_integer_token<T>(
        &self,
        digits: &str,
        radix: u32,
        ty: crate::types::IntegerType,
        min_magnitude: u128,
        wrap: fn(T) -> TokenKind,
    ) -> Result<TokenKind, LexError>
    where
        T: TryFrom<u128>,
    {
        let magnitude = u128::from_str_radix(digits, radix)
            .map_err(|_| self.error(format!("{ty} literal is out of range")))?;
        if let Ok(value) = T::try_from(magnitude) {
            Ok(wrap(value))
        } else if magnitude == min_magnitude {
            Ok(TokenKind::SignedMinMagnitude(Some(ty)))
        } else {
            Err(self.error(format!("{ty} literal is out of range")))
        }
    }

    fn unsigned_integer_token<T>(
        &self,
        digits: &str,
        radix: u32,
        wrap: fn(T) -> TokenKind,
        invalid: impl Fn() -> LexError,
    ) -> Result<TokenKind, LexError>
    where
        T: TryFrom<u128>,
    {
        let magnitude = u128::from_str_radix(digits, radix).map_err(|_| invalid())?;
        T::try_from(magnitude).map(wrap).map_err(|_| invalid())
    }

    fn identifier(&mut self) {
        while self.peek().is_some_and(is_identifier_continue) {
            self.advance();
        }
        let text = &self.source[self.start..self.current];
        let kind = match text {
            "let" => TokenKind::Let,
            "mut" => TokenKind::Mut,
            "move" => TokenKind::Move,
            "fn" => TokenKind::Fn,
            "static" => TokenKind::Static,
            "const" => TokenKind::Const,
            "macro" => TokenKind::Macro,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "while" => TokenKind::While,
            "loop" => TokenKind::Loop,
            "match" => TokenKind::Match,
            "struct" => TokenKind::Struct,
            "enum" => TokenKind::Enum,
            "impl" => TokenKind::Impl,
            "trait" => TokenKind::Trait,
            "type" => TokenKind::Type,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "as" => TokenKind::As,
            "return" => TokenKind::Return,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "mod" => TokenKind::Mod,
            "use" => TokenKind::Use,
            "crate" => TokenKind::Crate,
            "super" => TokenKind::Super,
            "pub" => TokenKind::Pub,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            _ => TokenKind::Identifier(text.to_owned()),
        };
        self.add(kind);
    }

    fn add(&mut self, kind: TokenKind) {
        self.tokens
            .push(Token::new(kind, self.span(self.start, self.current)));
    }

    fn error(&self, message: String) -> LexError {
        self.error_at(self.start, self.current, message)
    }

    fn error_at(&self, start: usize, end: usize, message: String) -> LexError {
        LexError {
            message,
            span: self.span(start, end),
        }
    }

    fn is_at_end(&self) -> bool {
        self.current >= self.source.len()
    }

    fn advance(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.current += ch.len_utf8();
        Some(ch)
    }

    fn take(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn peek(&self) -> Option<char> {
        self.source[self.current..].chars().next()
    }

    fn peek_next(&self) -> Option<char> {
        let mut chars = self.source[self.current..].chars();
        chars.next()?;
        chars.next()
    }
}

fn is_identifier_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

fn is_identifier_continue(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

#[cfg(test)]
#[path = "../tests/unit/lexer.rs"]
mod tests;
