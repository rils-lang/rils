use super::*;

impl Parser<'_> {
    pub(super) fn expression(&mut self) -> Result<Expr, ParseError> {
        self.assignment()
    }

    pub(super) fn assignment(&mut self) -> Result<Expr, ParseError> {
        let expression = self.range()?;
        if self.take(&TokenKind::Equal).is_some() {
            let value = self.assignment()?;
            let span = expression.span().merge(value.span());
            if matches!(
                &expression,
                Expr::Path { .. }
                    | Expr::Variable { .. }
                    | Expr::Member { .. }
                    | Expr::Index { .. }
                    | Expr::Unary {
                        operator: UnaryOp::Dereference,
                        ..
                    }
            ) {
                return Ok(Expr::Assign {
                    target: Box::new(expression),
                    value: Box::new(value),
                    span,
                });
            }
            return Err(ParseError {
                message: "invalid assignment target".into(),
                span: expression.span(),
            });
        }
        Ok(expression)
    }

    pub(super) fn range(&mut self) -> Result<Expr, ParseError> {
        let start = self.logical_or()?;
        if self.take(&TokenKind::DotDot).is_none() {
            return Ok(start);
        }
        let end = self.logical_or()?;
        let span = start.span().merge(end.span());
        Ok(Expr::Range {
            start: Box::new(start),
            end: Box::new(end),
            span,
        })
    }

    pub(super) fn logical_or(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.logical_and()?;
        while self.take(&TokenKind::OrOr).is_some() {
            let right = self.logical_and()?;
            let span = expression.span().merge(right.span());
            expression = Expr::Logical {
                left: Box::new(expression),
                operator: LogicalOp::Or,
                right: Box::new(right),
                span,
            };
        }
        Ok(expression)
    }

    pub(super) fn logical_and(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.equality()?;
        while self.take(&TokenKind::AndAnd).is_some() {
            let right = self.equality()?;
            let span = expression.span().merge(right.span());
            expression = Expr::Logical {
                left: Box::new(expression),
                operator: LogicalOp::And,
                right: Box::new(right),
                span,
            };
        }
        Ok(expression)
    }

    pub(super) fn equality(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.comparison()?;
        loop {
            let operator = if self.take(&TokenKind::EqualEqual).is_some() {
                BinaryOp::Equal
            } else if self.take(&TokenKind::BangEqual).is_some() {
                BinaryOp::NotEqual
            } else {
                break;
            };
            expression = self.binary(expression, operator, Self::comparison)?;
        }
        Ok(expression)
    }

    pub(super) fn comparison(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.bitwise_or()?;
        loop {
            let operator = if self.take(&TokenKind::Greater).is_some() {
                BinaryOp::Greater
            } else if self.take(&TokenKind::GreaterEqual).is_some() {
                BinaryOp::GreaterEqual
            } else if self.take(&TokenKind::Less).is_some() {
                BinaryOp::Less
            } else if self.take(&TokenKind::LessEqual).is_some() {
                BinaryOp::LessEqual
            } else {
                break;
            };
            expression = self.binary(expression, operator, Self::bitwise_or)?;
        }
        Ok(expression)
    }

    pub(super) fn bitwise_or(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.bitwise_xor()?;
        while self.take(&TokenKind::Pipe).is_some() {
            expression = self.binary(expression, BinaryOp::BitOr, Self::bitwise_xor)?;
        }
        Ok(expression)
    }

    pub(super) fn bitwise_xor(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.bitwise_and()?;
        while self.take(&TokenKind::Caret).is_some() {
            expression = self.binary(expression, BinaryOp::BitXor, Self::bitwise_and)?;
        }
        Ok(expression)
    }

    pub(super) fn bitwise_and(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.shift()?;
        while self.take(&TokenKind::Ampersand).is_some() {
            expression = self.binary(expression, BinaryOp::BitAnd, Self::shift)?;
        }
        Ok(expression)
    }

    pub(super) fn shift(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.term()?;
        loop {
            let operator = if self.take_adjacent_pair(&TokenKind::Less) {
                BinaryOp::ShiftLeft
            } else if self.take_adjacent_pair(&TokenKind::Greater) {
                BinaryOp::ShiftRight
            } else {
                break;
            };
            expression = self.binary(expression, operator, Self::term)?;
        }
        Ok(expression)
    }

    pub(super) fn term(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.factor()?;
        loop {
            let operator = if self.take(&TokenKind::Plus).is_some() {
                BinaryOp::Add
            } else if self.take(&TokenKind::Minus).is_some() {
                BinaryOp::Subtract
            } else {
                break;
            };
            expression = self.binary(expression, operator, Self::factor)?;
        }
        Ok(expression)
    }

    pub(super) fn factor(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.cast()?;
        loop {
            let operator = if self.take(&TokenKind::Star).is_some() {
                BinaryOp::Multiply
            } else if self.take(&TokenKind::Slash).is_some() {
                BinaryOp::Divide
            } else if self.take(&TokenKind::Percent).is_some() {
                BinaryOp::Remainder
            } else {
                break;
            };
            expression = self.binary(expression, operator, Self::cast)?;
        }
        Ok(expression)
    }

    pub(super) fn cast(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.unary()?;
        while self.take(&TokenKind::As).is_some() {
            let target = self.type_annotation()?;
            if !matches!(target, Type::Integer(_)) {
                return Err(ParseError {
                    message: "`as` currently supports concrete integer target types only".into(),
                    span: expression.span(),
                });
            }
            let span = expression.span().merge(self.previous().span);
            expression = Expr::Cast {
                operand: Box::new(expression),
                target,
                span,
            };
        }
        Ok(expression)
    }

    pub(super) fn binary(
        &mut self,
        left: Expr,
        operator: BinaryOp,
        parse_right: fn(&mut Self) -> Result<Expr, ParseError>,
    ) -> Result<Expr, ParseError> {
        let right = parse_right(self)?;
        let span = left.span().merge(right.span());
        Ok(Expr::Binary {
            left: Box::new(left),
            operator,
            right: Box::new(right),
            span,
        })
    }

    pub(super) fn unary(&mut self) -> Result<Expr, ParseError> {
        if let Some(token) = self.take(&TokenKind::Ampersand) {
            let mutable = self.take(&TokenKind::Mut).is_some();
            let target = self.unary()?;
            let span = token.span.merge(target.span());
            return Ok(Expr::Borrow {
                mutable,
                target: Box::new(target),
                span,
            });
        }
        if let Some(token) = self.take(&TokenKind::Star) {
            let operand = self.unary()?;
            let span = token.span.merge(operand.span());
            return Ok(Expr::Unary {
                operator: UnaryOp::Dereference,
                operand: Box::new(operand),
                span,
            });
        }
        if let Some(token) = self.take(&TokenKind::Bang) {
            let operand = self.unary()?;
            let span = token.span.merge(operand.span());
            return Ok(Expr::Unary {
                operator: UnaryOp::Not,
                operand: Box::new(operand),
                span,
            });
        }
        if let Some(token) = self.take(&TokenKind::Minus) {
            if !self.is_at_end()
                && !matches!(
                    self.stream
                        .cursor_at(self.position + 1)
                        .peek()
                        .map(|next| &next.kind),
                    Some(
                        TokenKind::Dot
                            | TokenKind::LeftParen
                            | TokenKind::LeftBracket
                            | TokenKind::Question
                    )
                )
                && let Some(value) = negated_scalar_literal(&self.peek().kind)
            {
                let number = self.advance().clone();
                return Ok(Expr::Literal {
                    value,
                    span: token.span.merge(number.span),
                });
            }
            let operand = self.unary()?;
            let span = token.span.merge(operand.span());
            return Ok(Expr::Unary {
                operator: UnaryOp::Negate,
                operand: Box::new(operand),
                span,
            });
        }
        self.call()
    }

    pub(super) fn call(&mut self) -> Result<Expr, ParseError> {
        let mut expression = self.primary()?;
        loop {
            if self.take(&TokenKind::LeftParen).is_some() {
                let arguments = self.with_record_literal_allowed(true, |parser| {
                    let mut arguments = Vec::new();
                    if !parser.check(&TokenKind::RightParen) {
                        loop {
                            arguments.push(parser.expression()?);
                            if parser.take(&TokenKind::Comma).is_none()
                                || parser.check(&TokenKind::RightParen)
                            {
                                break;
                            }
                        }
                    }
                    Ok(arguments)
                })?;
                let close = self.expect(&TokenKind::RightParen, "expected `)` after arguments")?;
                let span = expression.span().merge(close.span);
                expression = Expr::Call {
                    callee: Box::new(expression),
                    arguments,
                    span,
                };
            } else if self.take(&TokenKind::Dot).is_some() {
                let token = self.advance().clone();
                let (name, is_identifier, member_span) = match token.kind {
                    TokenKind::Identifier(name) => (name, true, token.span),
                    TokenKind::Integer(index) if index >= 0 => {
                        (index.to_string(), false, token.span)
                    }
                    TokenKind::Usize(index) => (index.to_string(), false, token.span),
                    _ => {
                        return Err(ParseError {
                            message: "expected member name or tuple index after `.`".into(),
                            span: token.span,
                        });
                    }
                };
                let mut arguments = Vec::new();
                let mut span = expression.span().merge(member_span);
                if is_identifier
                    && self.check(&TokenKind::ColonColon)
                    && self
                        .stream
                        .cursor_at(self.position + 1)
                        .peek()
                        .is_some_and(|next| next.kind == TokenKind::Less)
                {
                    self.advance(); // `::`
                    self.advance(); // `<`
                    while !self.check(&TokenKind::Greater) {
                        arguments.push(self.type_annotation()?);
                        if self.take(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    let greater = self.expect(
                        &TokenKind::Greater,
                        "expected `>` after explicit method type arguments",
                    )?;
                    if arguments.is_empty() {
                        return Err(ParseError {
                            message: "expected at least one type argument after `::<`".into(),
                            span: greater.span,
                        });
                    }
                    span = span.merge(greater.span);
                }
                expression = Expr::Member {
                    object: Box::new(expression),
                    name,
                    arguments,
                    span,
                };
            } else if self.take(&TokenKind::LeftBracket).is_some() {
                let index = self.with_record_literal_allowed(true, Self::expression)?;
                let close = self.expect(&TokenKind::RightBracket, "expected `]` after index")?;
                let span = expression.span().merge(close.span);
                expression = Expr::Index {
                    object: Box::new(expression),
                    index: Box::new(index),
                    span,
                };
            } else if let Some(question) = self.take(&TokenKind::Question) {
                let span = expression.span().merge(question.span);
                expression = Expr::Try {
                    operand: Box::new(expression),
                    span,
                };
            } else if self.looks_like_record_literal() {
                let Some(path) = expression_path(&expression) else {
                    break;
                };
                self.take(&TokenKind::LeftBrace);
                let mut fields = Vec::new();
                while !self.check(&TokenKind::RightBrace) {
                    let (name, name_span) =
                        self.expect_identifier("expected field name in constructor")?;
                    if fields
                        .iter()
                        .any(|existing: &crate::ast::RecordField| existing.name == name)
                    {
                        return Err(ParseError {
                            message: format!("duplicate field `{name}`"),
                            span: name_span,
                        });
                    }
                    let value = if self.take(&TokenKind::Colon).is_some() {
                        self.with_record_literal_allowed(true, Self::expression)?
                    } else {
                        Expr::Variable {
                            name: name.clone(),
                            span: name_span,
                        }
                    };
                    fields.push(crate::ast::RecordField {
                        name,
                        name_span,
                        value,
                    });
                    if self.take(&TokenKind::Comma).is_none() {
                        break;
                    }
                    if self.check(&TokenKind::RightBrace) {
                        break;
                    }
                }
                let right = self.expect(
                    &TokenKind::RightBrace,
                    "expected `}` after constructor fields",
                )?;
                expression = Expr::RecordLiteral {
                    path,
                    fields,
                    span: expression.span().merge(right.span),
                };
            } else {
                break;
            }
        }
        Ok(expression)
    }

    pub(super) fn primary(&mut self) -> Result<Expr, ParseError> {
        let token = self.advance().clone();
        if let Some(value) = scalar_literal(&token.kind) {
            return Ok(Expr::Literal {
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
        let expression = match token.kind {
            TokenKind::String(value) => Expr::Literal {
                value: Literal::String(value),
                span: token.span,
            },
            TokenKind::True => Expr::Literal {
                value: Literal::Bool(true),
                span: token.span,
            },
            TokenKind::False => Expr::Literal {
                value: Literal::Bool(false),
                span: token.span,
            },
            kind @ (TokenKind::Identifier(_) | TokenKind::Crate | TokenKind::Super) => {
                let anchored = !matches!(kind, TokenKind::Identifier(_));
                let name = match kind {
                    TokenKind::Identifier(name) => name,
                    TokenKind::Crate => "crate".into(),
                    TokenKind::Super => "super".into(),
                    _ => unreachable!(),
                };
                let mut segments = vec![name];
                let mut span = token.span;
                let mut member_span = token.span;
                let mut argument_groups: Vec<(usize, Vec<Type>)> = Vec::new();
                while self.take(&TokenKind::ColonColon).is_some() {
                    if self.take(&TokenKind::Less).is_some() {
                        let segment_index = segments.len() - 1;
                        if argument_groups
                            .last()
                            .is_some_and(|(index, _)| *index == segment_index)
                        {
                            return Err(self.error_here(
                                "duplicate explicit type argument group on the same path segment",
                            ));
                        }
                        let mut arguments = Vec::new();
                        while !self.check(&TokenKind::Greater) {
                            arguments.push(self.type_annotation()?);
                            if self.take(&TokenKind::Comma).is_none() {
                                break;
                            }
                        }
                        let greater = self.expect(
                            &TokenKind::Greater,
                            "expected `>` after explicit type arguments",
                        )?;
                        span = span.merge(greater.span);
                        argument_groups.push((segment_index, arguments));
                        if self.take(&TokenKind::ColonColon).is_none() {
                            break;
                        }
                    }
                    let (segment, segment_span) =
                        self.expect_path_segment("expected name after `::`")?;
                    segments.push(segment);
                    member_span = segment_span;
                    span = span.merge(segment_span);
                }
                if !argument_groups.is_empty() {
                    let last_index = segments.len() - 1;
                    let owner_index = segments.len().checked_sub(2);
                    let mut owner_arguments = Vec::new();
                    let mut arguments = Vec::new();
                    for (index, group) in argument_groups {
                        if index == last_index {
                            arguments = group;
                        } else if Some(index) == owner_index {
                            owner_arguments = group;
                        } else {
                            return Err(self.error_here(
                                "explicit type arguments are only allowed on the owner type and final path segment",
                            ));
                        }
                    }
                    Expr::GenericPath {
                        segments,
                        owner_arguments,
                        arguments,
                        member_span,
                        span,
                    }
                } else if segments.len() == 1 && !anchored {
                    Expr::Variable {
                        name: segments.pop().expect("one segment"),
                        span,
                    }
                } else {
                    Expr::Path { segments, span }
                }
            }
            TokenKind::Less => {
                let target = self.type_annotation()?;
                self.expect(&TokenKind::As, "expected `as` in qualified path")?;
                let trait_type = self.type_annotation()?;
                let Type::Named {
                    name: trait_name,
                    arguments,
                } = trait_type
                else {
                    return Err(self.error_here("expected trait name after `as`"));
                };
                let greater = self.expect(&TokenKind::Greater, "expected `>` after trait name")?;
                self.expect(&TokenKind::ColonColon, "expected `::` after qualified path")?;
                let (member, member_span) =
                    self.expect_identifier("expected member name after `::`")?;
                Expr::QualifiedPath {
                    target,
                    trait_name,
                    trait_arguments: arguments,
                    member,
                    span: token.span.merge(greater.span).merge(member_span),
                }
            }
            TokenKind::LeftParen => {
                if let Some(right) = self.take(&TokenKind::RightParen) {
                    return Ok(Expr::Literal {
                        value: Literal::Unit,
                        span: token.span.merge(right.span),
                    });
                }
                let previous = self.allow_empty_record_literal;
                self.allow_empty_record_literal = self.parenthesized_empty_record_ahead();
                let expression = self.with_record_literal_allowed(true, |parser| {
                    let first = parser.expression()?;
                    let expression = if parser.take(&TokenKind::Comma).is_none() {
                        parser.expect(&TokenKind::RightParen, "expected `)` after expression")?;
                        first
                    } else {
                        let mut elements = vec![first];
                        while !parser.check(&TokenKind::RightParen) {
                            elements.push(parser.expression()?);
                            if parser.take(&TokenKind::Comma).is_none() {
                                break;
                            }
                        }
                        let right =
                            parser.expect(&TokenKind::RightParen, "expected `)` after tuple")?;
                        Expr::Tuple {
                            elements,
                            span: token.span.merge(right.span),
                        }
                    };
                    Ok(expression)
                });
                self.allow_empty_record_literal = previous;
                expression?
            }
            TokenKind::LeftBracket => {
                if let Some(right) = self.take(&TokenKind::RightBracket) {
                    Expr::Array {
                        elements: Vec::new(),
                        repeat: None,
                        span: token.span.merge(right.span),
                    }
                } else {
                    self.with_record_literal_allowed(true, |parser| {
                        let first = parser.expression()?;
                        let (elements, repeat) = if parser.take(&TokenKind::Semicolon).is_some() {
                            (vec![first], Some(Box::new(parser.expression()?)))
                        } else {
                            let mut elements = vec![first];
                            while parser.take(&TokenKind::Comma).is_some()
                                && !parser.check(&TokenKind::RightBracket)
                            {
                                elements.push(parser.expression()?);
                            }
                            (elements, None)
                        };
                        let right =
                            parser.expect(&TokenKind::RightBracket, "expected `]` after array")?;
                        Ok(Expr::Array {
                            elements,
                            repeat,
                            span: token.span.merge(right.span),
                        })
                    })?
                }
            }
            TokenKind::LeftBrace => Expr::Block(self.block_after_left(token.span)?),
            TokenKind::If => self.if_expression(token.span)?,
            TokenKind::Match => self.match_expression(token.span)?,
            TokenKind::Move => {
                let empty_or_or = if self.take(&TokenKind::OrOr).is_some() {
                    true
                } else {
                    self.expect(
                        &TokenKind::Pipe,
                        "expected `|` or `||` after `move` in closure",
                    )?;
                    false
                };
                self.closure_expression(token.span, true, empty_or_or)?
            }
            TokenKind::Pipe => self.closure_expression(token.span, false, false)?,
            TokenKind::OrOr => self.closure_expression(token.span, false, true)?,
            _ => {
                return Err(ParseError {
                    message: format!("expected expression, found {}", token.kind.name()),
                    span: token.span,
                });
            }
        };
        Ok(expression)
    }

    fn closure_expression(
        &mut self,
        start: Span,
        is_move: bool,
        empty_or_or: bool,
    ) -> Result<Expr, ParseError> {
        let mut parameters = Vec::new();
        if !empty_or_or {
            while !self.check(&TokenKind::Pipe) {
                let mutable = self.take(&TokenKind::Mut).is_some();
                let (name, span) = self.expect_identifier("expected closure parameter name")?;
                let type_annotation = if self.take(&TokenKind::Colon).is_some() {
                    Some(self.type_annotation()?)
                } else {
                    None
                };
                parameters.push(Parameter {
                    name,
                    mutable,
                    type_annotation,
                    span,
                });
                if self.take(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            self.expect(&TokenKind::Pipe, "expected `|` after closure parameters")?;
        }
        let previous_loop_depth = std::mem::replace(&mut self.loop_depth, 0);
        let parsed = if self.take(&TokenKind::Arrow).is_some() {
            match self.type_annotation() {
                Ok(return_type) => self
                    .block("expected `{` for closure body with explicit return type")
                    .map(|body| (Some(return_type), body)),
                Err(error) => Err(error),
            }
        } else {
            self.expression().map(|body_expr| {
                let body = match body_expr {
                    Expr::Block(block) => block,
                    other => {
                        let span = other.span();
                        Block {
                            statements: vec![Stmt::Expr {
                                expression: other,
                                terminated: false,
                            }],
                            span,
                        }
                    }
                };
                (None, body)
            })
        };
        self.loop_depth = previous_loop_depth;
        let (return_type, body) = parsed?;
        let span = start.merge(body.span);
        Ok(Expr::Closure {
            is_move,
            parameters,
            return_type,
            body,
            span,
        })
    }

    pub(super) fn match_expression(&mut self, start: Span) -> Result<Expr, ParseError> {
        let value = self.with_record_literal_allowed(false, Self::expression)?;
        if !self.check(&TokenKind::LeftBrace)
            && let Some(end) = self.editor_statement_end()
        {
            return Ok(Expr::Match {
                value: Box::new(value),
                arms: Vec::new(),
                span: start.merge(end),
            });
        }
        self.expect(&TokenKind::LeftBrace, "expected `{` after match expression")?;
        let mut arms = Vec::new();

        while !self.check(&TokenKind::RightBrace) && !self.is_at_end() {
            let pattern = self.pattern()?;
            let guard = if self.take(&TokenKind::If).is_some() {
                Some(self.expression()?)
            } else {
                None
            };
            if !self.check(&TokenKind::FatArrow)
                && let Some(end) = self.editor_statement_end()
            {
                arms.push(MatchArm {
                    pattern,
                    guard,
                    expression: Expr::Literal {
                        value: Literal::Unit,
                        span: end,
                    },
                });
                continue;
            }
            self.expect(&TokenKind::FatArrow, "expected `=>` after match pattern")?;
            // Match arms whose body begins with a block-like expression (`{ ... }`, `if`,
            // `match`) terminate at the closing `}` (just like Rust's `ExpressionWithBlock`),
            // so a following tuple `(..)` or array `[..]` pattern is never parsed as a call
            // or index on the preceding arm body.
            let (expression, is_block_like) = match self.peek().kind {
                TokenKind::LeftBrace => (
                    Expr::Block(self.block("expected `{` to start match arm block")?),
                    true,
                ),
                TokenKind::If => {
                    let if_token = self.advance().clone();
                    (self.if_expression(if_token.span)?, true)
                }
                TokenKind::Match => {
                    let match_token = self.advance().clone();
                    (self.match_expression(match_token.span)?, true)
                }
                TokenKind::Return => {
                    let return_token = self.advance().clone();
                    let value = if self.check(&TokenKind::Comma)
                        || self.check(&TokenKind::RightBrace)
                        || self.is_at_end()
                    {
                        None
                    } else {
                        Some(self.expression()?)
                    };
                    let span = return_token
                        .span
                        .merge(value.as_ref().map_or(return_token.span, Expr::span));
                    (
                        Expr::Block(Block {
                            statements: vec![Stmt::Return { value, span }],
                            span,
                        }),
                        false,
                    )
                }
                TokenKind::Break => {
                    let break_token = self.advance().clone();
                    if self.loop_depth == 0 {
                        return Err(ParseError {
                            message: "`break` can only be used inside a loop".into(),
                            span: break_token.span,
                        });
                    }
                    let value = if self.check(&TokenKind::Comma)
                        || self.check(&TokenKind::RightBrace)
                        || self.is_at_end()
                    {
                        None
                    } else {
                        Some(self.expression()?)
                    };
                    let span = break_token
                        .span
                        .merge(value.as_ref().map_or(break_token.span, Expr::span));
                    (
                        Expr::Block(Block {
                            statements: vec![Stmt::Break { value, span }],
                            span,
                        }),
                        false,
                    )
                }
                TokenKind::Continue => {
                    let continue_token = self.advance().clone();
                    if self.loop_depth == 0 {
                        return Err(ParseError {
                            message: "`continue` can only be used inside a loop".into(),
                            span: continue_token.span,
                        });
                    }
                    let span = continue_token.span;
                    (
                        Expr::Block(Block {
                            statements: vec![Stmt::Continue { span }],
                            span,
                        }),
                        false,
                    )
                }
                _ if self.editor_source.is_some()
                    && (self.check(&TokenKind::RightBrace)
                        || self.check(&TokenKind::Comma)
                        || self.is_at_end()
                        || self.starts_statement_only()) =>
                {
                    let end = self.previous().span.end;
                    (
                        Expr::Literal {
                            value: Literal::Unit,
                            span: Span::in_source(self.previous().span.source, end, end),
                        },
                        true,
                    )
                }
                _ => (self.expression()?, false),
            };
            if self.take(&TokenKind::Comma).is_none()
                && !self.check(&TokenKind::RightBrace)
                && !is_block_like
            {
                return Err(self.error_here("expected `,` after match arm"));
            }
            arms.push(MatchArm {
                pattern,
                guard,
                expression,
            });
        }

        if arms.is_empty() && self.editor_source.is_none() {
            return Err(self.error_here("match expression requires at least one arm"));
        }
        let right = self.expect(&TokenKind::RightBrace, "expected `}` after match arms")?;
        Ok(Expr::Match {
            value: Box::new(value),
            arms,
            span: start.merge(right.span),
        })
    }
}
