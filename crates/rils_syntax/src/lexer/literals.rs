use super::{LexError, Lexer};
use crate::token::TokenKind;

const MAX_RAW_STRING_HASHES: usize = 255;

impl Lexer<'_> {
    pub(super) fn raw_string_hashes(&self) -> Option<usize> {
        let rest = &self.source.as_bytes()[self.current..];
        let hashes = rest.iter().take_while(|&&byte| byte == b'#').count();
        (rest.get(hashes) == Some(&b'"')).then_some(hashes)
    }

    pub(super) fn raw_string(&mut self, hashes: usize) -> Result<(), LexError> {
        if hashes > MAX_RAW_STRING_HASHES {
            self.current += hashes + 1;
            return Err(self.error(format!(
                "raw string literal cannot have more than {MAX_RAW_STRING_HASHES} `#` delimiters"
            )));
        }
        // Consume the opening `#*` and `"`.
        self.current += hashes + 1;
        let mut value = String::new();
        while let Some(ch) = self.advance() {
            if ch == '"' && self.has_hashes(hashes) {
                self.current += hashes;
                self.add(TokenKind::String(value));
                return Ok(());
            }
            if ch == '\r' && self.take('\n') {
                value.push('\n');
            } else {
                value.push(ch);
            }
        }
        Err(self.error("unterminated raw string".into()))
    }

    pub(super) fn string(&mut self) -> Result<(), LexError> {
        let mut value = String::new();
        loop {
            match self.advance() {
                Some('"') => break,
                Some('\\') => {
                    let escape_start = self.current - 1;
                    if let Some(ch) = self.scan_escape(escape_start, true)? {
                        value.push(ch);
                    }
                }
                Some('\r') if self.take('\n') => value.push('\n'),
                Some(ch) => value.push(ch),
                None => return Err(self.error("unterminated string".into())),
            }
        }
        self.add(TokenKind::String(value));
        Ok(())
    }

    pub(super) fn character(&mut self) -> Result<(), LexError> {
        let value = match self.advance() {
            Some('\\') => {
                let escape_start = self.current - 1;
                self.scan_escape(escape_start, false)?
                    .expect("character literal escapes never produce line continuations")
            }
            Some('\'') => return Err(self.error("empty character literal".into())),
            None | Some('\n') | Some('\r') => {
                return Err(self.error("unterminated character literal".into()));
            }
            Some(value) => value,
        };
        match self.advance() {
            Some('\'') => {
                self.add(TokenKind::Char(value));
                Ok(())
            }
            None | Some('\n') | Some('\r') => {
                Err(self.error("unterminated character literal".into()))
            }
            Some(_) => {
                Err(self.error("character literal must contain exactly one character".into()))
            }
        }
    }

    fn scan_escape(
        &mut self,
        escape_start: usize,
        allow_continuation: bool,
    ) -> Result<Option<char>, LexError> {
        match self.advance() {
            Some('n') => Ok(Some('\n')),
            Some('r') => Ok(Some('\r')),
            Some('t') => Ok(Some('\t')),
            Some(first @ '0'..='7') => self.scan_octal_escape(escape_start, first).map(Some),
            Some('\'') => Ok(Some('\'')),
            Some('"') => Ok(Some('"')),
            Some('\\') => Ok(Some('\\')),
            Some('x') => self.scan_ascii_hex_escape(escape_start).map(Some),
            Some('u') => self.scan_unicode_escape(escape_start).map(Some),
            Some('\n') if allow_continuation => {
                self.skip_continuation_whitespace();
                Ok(None)
            }
            Some('\r') if allow_continuation && self.take('\n') => {
                self.skip_continuation_whitespace();
                Ok(None)
            }
            Some('\n') if !allow_continuation => Err(self.error_at(
                escape_start,
                self.current,
                "line continuation escape is only supported in string literals".into(),
            )),
            Some('\r') if !allow_continuation && self.take('\n') => Err(self.error_at(
                escape_start,
                self.current,
                "line continuation escape is only supported in string literals".into(),
            )),
            Some(other) => Err(self.error_at(
                escape_start,
                self.current,
                format!("unsupported escape sequence `\\{other}`"),
            )),
            None => Err(self.error(if allow_continuation {
                "unterminated string".into()
            } else {
                "unterminated character literal".into()
            })),
        }
    }

    fn scan_octal_escape(&mut self, escape_start: usize, first: char) -> Result<char, LexError> {
        let mut value: u32 = first.to_digit(8).expect("octal digit");
        for _ in 0..2 {
            let Some(next @ '0'..='7') = self.peek() else {
                break;
            };
            self.advance();
            value = (value << 3) | next.to_digit(8).expect("octal digit");
        }
        if value > 0x7F {
            let raw = &self.source[escape_start..self.current];
            return Err(self.error_at(
                escape_start,
                self.current,
                format!(
                    "out of range octal escape `{raw}`: must be at most `\\177` (use `\\u{{...}}` for Unicode scalar values)"
                ),
            ));
        }
        Ok((value as u8) as char)
    }

    fn scan_ascii_hex_escape(&mut self, escape_start: usize) -> Result<char, LexError> {
        let mut value: u8 = 0;
        for _ in 0..2 {
            let Some(ch) = self.peek() else {
                return Err(self.error_at(
                    escape_start,
                    self.current,
                    "numeric character escape is too short: expected 2 hex digits".into(),
                ));
            };
            if matches!(ch, '"' | '\'' | '\n' | '\r') {
                return Err(self.error_at(
                    escape_start,
                    self.current,
                    "numeric character escape is too short: expected 2 hex digits".into(),
                ));
            }
            self.advance();
            let Some(digit) = ch.to_digit(16) else {
                return Err(self.error_at(
                    escape_start,
                    self.current,
                    format!("invalid character in numeric escape: `{ch}`"),
                ));
            };
            value = (value << 4) | (digit as u8);
        }
        if value > 0x7F {
            return Err(self.error_at(
                escape_start,
                self.current,
                format!(
                    "out of range hex escape `\\x{value:02X}`: must be at most `\\x7F` (use `\\u{{...}}` for Unicode scalar values)"
                ),
            ));
        }
        Ok(value as char)
    }

    fn scan_unicode_escape(&mut self, escape_start: usize) -> Result<char, LexError> {
        if !self.take('{') {
            return Err(self.error_at(
                escape_start,
                self.current,
                "incorrect unicode escape sequence: expected `{` after `\\u`".into(),
            ));
        }
        if self.take('}') {
            return Err(self.error_at(escape_start, self.current, "empty unicode escape".into()));
        }
        if self.take('_') {
            return Err(self.error_at(
                escape_start,
                self.current,
                "invalid unicode escape: must start with a hex digit, not `_`".into(),
            ));
        }

        let mut value: u32 = 0;
        let mut hex_digits: usize = 0;
        loop {
            let Some(ch) = self.peek() else {
                return Err(self.error_at(
                    escape_start,
                    self.current,
                    "unterminated unicode escape: expected `}`".into(),
                ));
            };
            if ch == '}' {
                self.advance();
                break;
            }
            if ch == '_' {
                self.advance();
                continue;
            }
            if matches!(ch, '"' | '\'' | '\n' | '\r') {
                return Err(self.error_at(
                    escape_start,
                    self.current,
                    "unterminated unicode escape: expected `}`".into(),
                ));
            }
            self.advance();
            let Some(digit) = ch.to_digit(16) else {
                return Err(self.error_at(
                    escape_start,
                    self.current,
                    format!("invalid character in unicode escape: `{ch}`"),
                ));
            };
            hex_digits += 1;
            if hex_digits <= 6 {
                value = (value << 4) | digit;
            }
        }

        if hex_digits == 0 {
            return Err(self.error_at(escape_start, self.current, "empty unicode escape".into()));
        }
        if hex_digits > 6 {
            return Err(self.error_at(
                escape_start,
                self.current,
                "overlong unicode escape: must have at most 6 hex digits".into(),
            ));
        }
        char::from_u32(value).ok_or_else(|| {
            let message = if (0xD800..=0xDFFF).contains(&value) {
                format!(
                    "invalid unicode escape `\\u{{{value:X}}}`: must not be a surrogate code point"
                )
            } else {
                format!(
                    "invalid unicode escape `\\u{{{value:X}}}`: must be at most `\\u{{10FFFF}}`"
                )
            };
            self.error_at(escape_start, self.current, message)
        })
    }

    fn skip_continuation_whitespace(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\n' | '\r')) {
            self.advance();
        }
    }

    fn has_hashes(&self, count: usize) -> bool {
        let rest = &self.source.as_bytes()[self.current..];
        rest.len() >= count && rest[..count].iter().all(|&byte| byte == b'#')
    }
}
