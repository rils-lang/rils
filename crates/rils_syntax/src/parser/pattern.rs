use super::*;

impl Parser<'_> {
    pub(super) fn pattern(&mut self) -> Result<Pattern, ParseError> {
        let leading_pipe = self.take(&TokenKind::Pipe).map(|token| token.span);
        let first = self.single_pattern()?;
        if !self.check(&TokenKind::Pipe) {
            return Ok(first);
        }
        let mut span = leading_pipe
            .map(|start| start.merge(first.span()))
            .unwrap_or_else(|| first.span());
        let mut patterns = vec![first];
        while self.take(&TokenKind::Pipe).is_some() {
            let next = self.single_pattern()?;
            span = span.merge(next.span());
            patterns.push(next);
        }
        Ok(Pattern::Or { patterns, span })
    }

    fn sequence_pattern_item(&mut self, saw_rest: &mut bool) -> Result<Pattern, ParseError> {
        if let Some(rest) = self.take(&TokenKind::DotDot) {
            if *saw_rest {
                return Err(ParseError {
                    message: "only one `..` rest pattern is allowed".into(),
                    span: rest.span,
                });
            }
            *saw_rest = true;
            return Ok(Pattern::Rest { span: rest.span });
        }
        self.pattern()
    }

    fn single_pattern(&mut self) -> Result<Pattern, ParseError> {
        let token = self.advance().clone();
        if let Some(value) = scalar_literal(&token.kind) {
            return Ok(Pattern::Literal {
                value,
                span: token.span,
            });
        }
        if let TokenKind::SignedMinMagnitude(ty) = token.kind {
            return Err(ParseError {
                message: signed_min_out_of_range_message(ty),
                span: token.span,
            });
        }
        match token.kind {
            TokenKind::Mut => {
                let (name, name_span) = match self.advance().clone() {
                    Token {
                        kind: TokenKind::Identifier(name),
                        span,
                    } if name != "_" => (name, span),
                    next => {
                        return Err(ParseError {
                            message: "expected binding name after `mut` in pattern".into(),
                            span: next.span,
                        });
                    }
                };
                if self.check(&TokenKind::ColonColon)
                    || self.check(&TokenKind::LeftParen)
                    || self.check(&TokenKind::LeftBrace)
                {
                    return Err(ParseError {
                        message: format!(
                            "`mut` can only precede a pattern binding, not `{name}`"
                        ),
                        span: token.span,
                    });
                }
                if self.take(&TokenKind::At).is_some() {
                    let sub = self.single_pattern()?;
                    let full_span = token.span.merge(sub.span());
                    return Ok(Pattern::At {
                        name,
                        name_span,
                        mutable: true,
                        pattern: Box::new(sub),
                        span: full_span,
                    });
                }
                Ok(Pattern::Binding {
                    name,
                    mutable: true,
                    span: name_span,
                })
            }
            TokenKind::Identifier(name) if name == "_" => {
                Ok(Pattern::Wildcard { span: token.span })
            }
            TokenKind::Identifier(name) => self.named_pattern(name, token.span),
            TokenKind::Crate => self.named_pattern("crate".into(), token.span),
            TokenKind::Super => self.named_pattern("super".into(), token.span),
            TokenKind::String(value) => Ok(Pattern::Literal {
                value: Literal::String(value),
                span: token.span,
            }),
            TokenKind::True => Ok(Pattern::Literal {
                value: Literal::Bool(true),
                span: token.span,
            }),
            TokenKind::False => Ok(Pattern::Literal {
                value: Literal::Bool(false),
                span: token.span,
            }),
            TokenKind::DotDot => Err(ParseError {
                message: "`..` rest pattern is only allowed inside tuple, array, tuple variant, or record patterns".into(),
                span: token.span,
            }),
            TokenKind::LeftParen => {
                if let Some(right) = self.take(&TokenKind::RightParen) {
                    return Ok(Pattern::Literal {
                        value: Literal::Unit,
                        span: token.span.merge(right.span),
                    });
                }
                let mut saw_rest = false;
                let first = self.sequence_pattern_item(&mut saw_rest)?;
                if self.take(&TokenKind::Comma).is_some() {
                    let mut elements = vec![first];
                    while !self.check(&TokenKind::RightParen) && !self.is_at_end() {
                        elements.push(self.sequence_pattern_item(&mut saw_rest)?);
                        if self.take(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    let right =
                        self.expect(&TokenKind::RightParen, "expected `)` after tuple pattern")?;
                    Ok(Pattern::Tuple {
                        elements,
                        span: token.span.merge(right.span),
                    })
                } else if matches!(first, Pattern::Rest { .. }) {
                    let right =
                        self.expect(&TokenKind::RightParen, "expected `)` after tuple pattern")?;
                    Ok(Pattern::Tuple {
                        elements: vec![first],
                        span: token.span.merge(right.span),
                    })
                } else {
                    self.expect(&TokenKind::RightParen, "expected `)` after pattern")?;
                    Ok(first)
                }
            }
            TokenKind::LeftBracket => {
                let mut elements = Vec::new();
                let mut saw_rest = false;
                while !self.check(&TokenKind::RightBracket) && !self.is_at_end() {
                    elements.push(self.sequence_pattern_item(&mut saw_rest)?);
                    if self.take(&TokenKind::Comma).is_none() {
                        break;
                    }
                }
                let right =
                    self.expect(&TokenKind::RightBracket, "expected `]` after array pattern")?;
                Ok(Pattern::Array {
                    elements,
                    span: token.span.merge(right.span),
                })
            }
            TokenKind::Minus => {
                let number = self.advance().clone();
                match negated_scalar_literal(&number.kind) {
                    Some(value) => Ok(Pattern::Literal {
                        value,
                        span: token.span.merge(number.span),
                    }),
                    None => Err(ParseError {
                        message: "expected number after `-` in pattern".into(),
                        span: number.span,
                    }),
                }
            }
            _ => Err(ParseError {
                message: format!("expected pattern, found {}", token.kind.name()),
                span: token.span,
            }),
        }
    }

    pub(super) fn named_pattern(
        &mut self,
        name: String,
        start: Span,
    ) -> Result<Pattern, ParseError> {
        let mut path = vec![name];
        let mut span = start;
        while self.take(&TokenKind::ColonColon).is_some() {
            let (segment, segment_span) =
                self.expect_path_segment("expected variant name after `::`")?;
            path.push(segment);
            span = span.merge(segment_span);
        }

        if self.take(&TokenKind::LeftParen).is_some() {
            let mut fields = Vec::new();
            let mut saw_rest = false;
            while !self.check(&TokenKind::RightParen) && !self.is_at_end() {
                fields.push(self.sequence_pattern_item(&mut saw_rest)?);
                if self.take(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            let right = self.expect(&TokenKind::RightParen, "expected `)` after tuple pattern")?;
            return Ok(Pattern::TupleVariant {
                path,
                fields,
                span: start.merge(right.span),
            });
        }

        if self.take(&TokenKind::LeftBrace).is_some() {
            let mut fields = Vec::new();
            let mut field_spans = Vec::new();
            let mut has_rest = false;
            while !self.check(&TokenKind::RightBrace) && !self.is_at_end() {
                if let Some(rest) = self.take(&TokenKind::DotDot) {
                    has_rest = true;
                    let _ = self.take(&TokenKind::Comma);
                    if !self.check(&TokenKind::RightBrace) {
                        return Err(ParseError {
                            message: "cannot have fields after `..` in record pattern".into(),
                            span: rest.span,
                        });
                    }
                    break;
                }
                let mut_token = self.take(&TokenKind::Mut).map(|token| token.span);
                let (field_name, field_span) =
                    self.expect_identifier("expected field name in record pattern")?;
                if fields
                    .iter()
                    .any(|(existing, _): &(String, Pattern)| existing == &field_name)
                {
                    return Err(ParseError {
                        message: format!("duplicate field `{field_name}` in pattern"),
                        span: field_span,
                    });
                }
                let pattern = if let Some(colon) = self.take(&TokenKind::Colon) {
                    if mut_token.is_some() {
                        return Err(ParseError {
                            message: "place `mut` after `:` on the bound variable, not before the field name".into(),
                            span: colon.span,
                        });
                    }
                    self.pattern()?
                } else {
                    Pattern::Binding {
                        name: field_name.clone(),
                        mutable: mut_token.is_some(),
                        span: field_span,
                    }
                };
                fields.push((field_name, pattern));
                field_spans.push(field_span);
                if self.take(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            let right = self.expect(&TokenKind::RightBrace, "expected `}` after record pattern")?;
            return Ok(Pattern::Record {
                field_spans,
                path,
                fields,
                has_rest,
                span: start.merge(right.span),
            });
        }

        if path.len() == 1 {
            let name = path.pop().expect("one path segment");
            if self.take(&TokenKind::At).is_some() {
                let sub = self.single_pattern()?;
                let full_span = start.merge(sub.span());
                return Ok(Pattern::At {
                    name,
                    name_span: start,
                    mutable: false,
                    pattern: Box::new(sub),
                    span: full_span,
                });
            }
            Ok(Pattern::Binding {
                name,
                mutable: false,
                span,
            })
        } else {
            Ok(Pattern::Path { path, span })
        }
    }
}
