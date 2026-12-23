use super::*;

impl Parser<'_> {
    // Only statement productions may synthesize this punctuation. Semicolons
    // inside array types and repeat expressions retain their grammatical role.
    pub(super) fn editor_statement_end(&self) -> Option<Span> {
        let (source, text) = self.editor_source?;
        let previous = self.previous().span;
        let next = self.peek();
        if previous.source != source || next.span.source != source {
            return None;
        }
        let boundary = self.is_at_end()
            || next.kind == TokenKind::RightBrace
            || self.starts_statement_only()
            || text
                .get(previous.end..next.span.start)
                .is_some_and(|gap| gap.contains('\n'));
        boundary.then(|| Span::in_source(source, previous.end, previous.end))
    }

    pub(super) fn starts_statement_only(&self) -> bool {
        matches!(
            self.peek().kind,
            TokenKind::Let
                | TokenKind::Const
                | TokenKind::Static
                | TokenKind::Return
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::Use
                | TokenKind::Pub
                | TokenKind::Struct
                | TokenKind::Enum
                | TokenKind::Impl
                | TokenKind::Trait
                | TokenKind::Type
                | TokenKind::Mod
                | TokenKind::Fn
        )
    }

    pub(super) fn declaration_terminator(&mut self) -> Option<Span> {
        // A brace on the following line belongs to this declaration.
        if self.check(&TokenKind::LeftBrace) {
            return None;
        }
        self.take(&TokenKind::Semicolon)
            .map(|token| token.span)
            .or_else(|| self.editor_statement_end())
    }

    pub(super) fn statement_end(&mut self, message: &str) -> Result<Span, ParseError> {
        self.take(&TokenKind::Semicolon)
            .map(|token| token.span)
            .or_else(|| self.editor_statement_end())
            .ok_or_else(|| self.error_here(message))
    }

    pub(super) fn editor_or_block(&mut self, message: &str) -> Result<Block, ParseError> {
        if self.check(&TokenKind::LeftBrace) {
            self.block(message)
        } else if let Some(span) = self.editor_statement_end() {
            Ok(Block {
                statements: Vec::new(),
                span,
            })
        } else {
            self.block(message)
        }
    }

    pub(super) fn with_record_literal_allowed<T>(
        &mut self,
        allowed: bool,
        parse: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        let previous = self.allow_record_literal;
        self.allow_record_literal = allowed;
        let result = parse(self);
        self.allow_record_literal = previous;
        result
    }

    pub(super) fn if_expression(&mut self, start: Span) -> Result<Expr, ParseError> {
        if self.take(&TokenKind::Let).is_some() {
            let pattern = self.pattern()?;
            self.expect(&TokenKind::Equal, "expected `=` after `if let` pattern")?;
            let value = self.with_record_literal_allowed(false, Self::expression)?;
            let then_branch = self.editor_or_block("expected `{` after `if let` expression")?;
            let else_branch = self.parse_else_branch()?;
            let end = else_branch
                .as_ref()
                .map_or(then_branch.span, |branch| branch.span());
            return Ok(Expr::IfLet {
                pattern: Box::new(pattern),
                value: Box::new(value),
                then_branch,
                else_branch,
                span: start.merge(end),
            });
        }
        let condition = self.with_record_literal_allowed(false, Self::expression)?;
        let then_branch = self.editor_or_block("expected `{` after `if` condition")?;
        let else_branch = self.parse_else_branch()?;
        let end = else_branch
            .as_ref()
            .map_or(then_branch.span, |branch| branch.span());
        Ok(Expr::If {
            condition: Box::new(condition),
            then_branch,
            else_branch,
            span: start.merge(end),
        })
    }

    fn parse_else_branch(&mut self) -> Result<Option<Box<Expr>>, ParseError> {
        if self.take(&TokenKind::Else).is_some() {
            if let Some(if_token) = self.take(&TokenKind::If) {
                Ok(Some(Box::new(self.if_expression(if_token.span)?)))
            } else {
                Ok(Some(Box::new(Expr::Block(
                    self.editor_or_block("expected `{` or `if` after `else`")?,
                ))))
            }
        } else {
            Ok(None)
        }
    }

    pub(super) fn block(&mut self, message: &str) -> Result<Block, ParseError> {
        let left = self.expect(&TokenKind::LeftBrace, message)?;
        self.block_after_left(left.span)
    }

    pub(super) fn block_after_left(&mut self, left: Span) -> Result<Block, ParseError> {
        self.block_depth += 1;
        let result = self.with_record_literal_allowed(true, |parser| {
            let mut statements = Vec::new();
            while !parser.check(&TokenKind::RightBrace) && !parser.is_at_end() {
                statements.push(parser.statement()?);
            }
            let right = parser.expect(&TokenKind::RightBrace, "expected `}` after block")?;
            Ok(Block {
                statements,
                span: left.merge(right.span),
            })
        });
        self.block_depth -= 1;
        result
    }

    pub(super) fn expect_identifier(
        &mut self,
        message: &str,
    ) -> Result<(String, Span), ParseError> {
        let token = self.advance().clone();
        if let TokenKind::Identifier(name) = token.kind {
            Ok((name, token.span))
        } else {
            Err(ParseError {
                message: message.into(),
                span: token.span,
            })
        }
    }

    pub(super) fn visibility_after_pub(&mut self) -> Result<Visibility, ParseError> {
        use crate::ast::VisibilityScope;
        if self.take(&TokenKind::LeftParen).is_none() {
            return Ok(Visibility::Public);
        }
        let scope = if self.take(&TokenKind::In).is_some() {
            let (anchor, span) = self.expect_path_segment("expected a visibility scope path")?;
            if !matches!(anchor.as_str(), "crate" | "self" | "super") {
                return Err(ParseError {
                    message: "visibility paths must start with `crate`, `self`, or `super`".into(),
                    span,
                });
            }
            let mut path = vec![anchor];
            while self.take(&TokenKind::ColonColon).is_some() {
                let (segment, span) =
                    self.expect_path_segment("expected a module in the visibility path")?;
                if matches!(segment.as_str(), "self" | "crate")
                    || (segment == "super"
                        && !path
                            .last()
                            .is_some_and(|part| matches!(part.as_str(), "self" | "super")))
                {
                    return Err(ParseError {
                        message: "invalid anchor in visibility path".into(),
                        span,
                    });
                }
                path.push(segment);
            }
            VisibilityScope::In(path)
        } else {
            let (scope, span) = self
                .expect_path_segment("expected `crate`, `super`, `self`, or `in` in visibility")?;
            match scope.as_str() {
                "crate" => VisibilityScope::Crate,
                "self" => VisibilityScope::SelfModule,
                "super" => VisibilityScope::ParentModule,
                _ => {
                    return Err(ParseError {
                        message: "unknown visibility scope".into(),
                        span,
                    });
                }
            }
        };
        self.expect(
            &TokenKind::RightParen,
            "expected `)` after visibility scope",
        )?;
        Ok(Visibility::Restricted(scope))
    }

    pub(super) fn expect_path_segment(
        &mut self,
        message: &str,
    ) -> Result<(String, Span), ParseError> {
        let token = self.advance().clone();
        match token.kind {
            TokenKind::Identifier(name) => Ok((name, token.span)),
            TokenKind::Crate => Ok(("crate".into(), token.span)),
            TokenKind::Super => Ok(("super".into(), token.span)),
            _ => Err(ParseError {
                message: message.into(),
                span: token.span,
            }),
        }
    }

    pub(super) fn expect(&mut self, kind: &TokenKind, message: &str) -> Result<Token, ParseError> {
        self.take(kind).ok_or_else(|| self.error_here(message))
    }

    pub(super) fn take(&mut self, kind: &TokenKind) -> Option<Token> {
        let (token, next) = self.stream.cursor_at(self.position).take(kind)?;
        self.position = next.position();
        Some(token.clone())
    }

    pub(super) fn take_adjacent_pair(&mut self, kind: &TokenKind) -> bool {
        let Some(first) = self.stream.cursor_at(self.position).peek() else {
            return false;
        };
        if &first.kind != kind {
            return false;
        }
        let Some(second) = self.stream.cursor_at(self.position + 1).peek() else {
            return false;
        };
        if &second.kind != kind {
            return false;
        }
        if first.span.source != second.span.source || first.span.end != second.span.start {
            return false;
        }
        self.advance();
        self.advance();
        true
    }

    pub(super) fn check(&self, kind: &TokenKind) -> bool {
        self.stream.cursor_at(self.position).check(kind)
    }

    pub(super) fn advance(&mut self) -> &Token {
        let cursor = self.stream.cursor_at(self.position);
        if let Some((token, next)) = cursor.advance() {
            self.position = next.position();
            token
        } else {
            &self.fallback_token
        }
    }

    pub(super) fn peek(&self) -> &Token {
        self.stream
            .cursor_at(self.position)
            .peek()
            .or_else(|| self.stream.cursor_at(self.position).previous())
            .unwrap_or(&self.fallback_token)
    }

    pub(super) fn previous(&self) -> &Token {
        self.stream
            .cursor_at(self.position)
            .previous()
            .unwrap_or(&self.fallback_token)
    }

    pub(super) fn error_here(&self, message: impl Into<String>) -> ParseError {
        ParseError {
            message: message.into(),
            span: self.peek().span,
        }
    }

    pub(super) fn looks_like_record_literal(&self) -> bool {
        if !self.check(&TokenKind::LeftBrace) {
            return false;
        }
        let next = self.stream.cursor_at(self.position + 1).peek();
        if next.is_some_and(|token| matches!(token.kind, TokenKind::RightBrace)) {
            return self.allow_empty_record_literal;
        }
        if !next.is_some_and(|token| matches!(token.kind, TokenKind::Identifier(_))) {
            return false;
        }
        let after = self.stream.cursor_at(self.position + 2).peek();
        if after.is_some_and(|token| matches!(token.kind, TokenKind::Colon)) {
            return true;
        }
        self.allow_record_literal
            && after
                .is_some_and(|token| matches!(token.kind, TokenKind::Comma | TokenKind::RightBrace))
    }

    pub(super) fn parenthesized_empty_record_ahead(&self) -> bool {
        matches!(
            self.stream
                .cursor_at(self.position)
                .peek()
                .map(|token| &token.kind),
            Some(TokenKind::Identifier(_))
        ) && matches!(
            self.stream
                .cursor_at(self.position + 1)
                .peek()
                .map(|token| &token.kind),
            Some(TokenKind::LeftBrace)
        ) && matches!(
            self.stream
                .cursor_at(self.position + 2)
                .peek()
                .map(|token| &token.kind),
            Some(TokenKind::RightBrace)
        ) && matches!(
            self.stream
                .cursor_at(self.position + 3)
                .peek()
                .map(|token| &token.kind),
            Some(TokenKind::RightParen)
        )
    }

    pub(super) fn generic_parameters(
        &mut self,
        allow_defaults: bool,
    ) -> Result<Vec<GenericParameter>, ParseError> {
        if self.take(&TokenKind::Less).is_none() {
            return Ok(Vec::new());
        }
        let mut parameters = Vec::new();
        let first_reference = self.type_references.len();
        self.generic_scopes.push(Vec::new());
        loop {
            let is_const = self.take(&TokenKind::Const).is_some();
            let (name, span) = self.expect_identifier("expected generic parameter name")?;
            if parameters
                .iter()
                .any(|parameter: &GenericParameter| parameter.name == name)
            {
                return Err(ParseError {
                    message: format!("duplicate generic parameter `{name}`"),
                    span,
                });
            }
            let mut bounds = Vec::new();
            if is_const {
                self.expect(
                    &TokenKind::Colon,
                    "expected `: usize` after const parameter",
                )?;
                let ty = self.type_annotation()?;
                if ty != Type::USIZE {
                    return Err(ParseError {
                        message: "const parameters currently require usize".into(),
                        span,
                    });
                }
            } else if self.take(&TokenKind::Colon).is_some() {
                loop {
                    let bound = self.trait_bound_annotation()?;
                    let (Type::Named { .. } | Type::ConstrainedTrait { .. }) = &bound else {
                        return Err(self.error_here("expected trait name in generic bound"));
                    };
                    if bounds.contains(&bound) {
                        return Err(ParseError {
                            message: format!("duplicate trait bound `{bound}`"),
                            span,
                        });
                    }
                    bounds.push(bound);
                    if self.take(&TokenKind::Plus).is_none() {
                        break;
                    }
                }
            }
            let default = if self.take(&TokenKind::Equal).is_some() {
                if is_const {
                    return Err(self.error_here("const generic defaults are not supported yet"));
                }
                Some(self.type_annotation()?)
            } else {
                if parameters
                    .iter()
                    .any(|parameter: &GenericParameter| parameter.default.is_some())
                {
                    return Err(self
                        .error_here("generic parameters without defaults must precede defaults"));
                }
                None
            };
            parameters.push(GenericParameter {
                is_const,
                name,
                bounds,
                default,
                span,
            });
            *self
                .generic_scopes
                .last_mut()
                .expect("generic scope exists") = parameters.clone();
            if self.take(&TokenKind::Comma).is_none() || self.check(&TokenKind::Greater) {
                break;
            }
        }
        self.expect(&TokenKind::Greater, "expected `>` after generic parameters")?;
        self.generic_scopes.pop();
        // Bounds may mention later parameters. Normalize defaults as well so
        // their forward dependencies can be diagnosed below.
        let bindings = parameters
            .iter()
            .filter(|parameter| !parameter.is_const)
            .map(|parameter| {
                (
                    parameter.name.clone(),
                    Type::Variable(parameter.name.clone()),
                )
            })
            .collect();
        for parameter in &mut parameters {
            parameter.bounds = parameter
                .bounds
                .iter()
                .map(|bound| bound.substitute(&bindings))
                .collect();
            parameter.default = parameter
                .default
                .as_ref()
                .map(|default| default.substitute(&bindings));
        }
        for reference in &mut self.type_references[first_reference..] {
            if reference.path.len() == 1
                && reference.definition_span.is_none()
                && let Some(parameter) = parameters
                    .iter()
                    .find(|parameter| parameter.name == reference.name)
            {
                reference.definition_span = Some(parameter.span);
            }
        }
        for (index, parameter) in parameters.iter().enumerate() {
            if let Some(default) = &parameter.default {
                if !allow_defaults {
                    return Err(ParseError {
                        message: "generic defaults are only supported on structs, enums, traits and type aliases".into(),
                        span: parameter.span,
                    });
                }
                let forbidden = parameters[index..]
                    .iter()
                    .map(|parameter| (parameter.name.clone(), Type::Unit))
                    .collect();
                if default.substitute(&forbidden) != *default {
                    return Err(ParseError {
                        message: "generic defaults may only refer to earlier parameters".into(),
                        span: parameter.span,
                    });
                }
            }
        }
        Ok(parameters)
    }
}
