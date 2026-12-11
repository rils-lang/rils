use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UnsizedContext {
    None,
    SharedRef,
    MutableRef,
    ImplTarget,
    TraitBound,
}

impl Parser<'_> {
    pub(super) fn type_annotation(&mut self) -> Result<Type, ParseError> {
        self.type_annotation_inner(UnsizedContext::None)
    }

    pub(super) fn trait_bound_annotation(&mut self) -> Result<Type, ParseError> {
        self.type_annotation_inner(UnsizedContext::TraitBound)
    }

    pub(super) fn type_annotation_inner(
        &mut self,
        unsized_context: UnsizedContext,
    ) -> Result<Type, ParseError> {
        if self.take(&TokenKind::Less).is_some() {
            let base = self.type_annotation()?;
            self.expect(&TokenKind::As, "expected `as` in qualified associated type")?;
            let trait_type = self.type_annotation()?;
            let Type::Named {
                name: trait_name,
                arguments,
            } = trait_type
            else {
                return Err(self.error_here("expected trait name after `as`"));
            };
            let trait_arguments = arguments;
            self.expect(&TokenKind::Greater, "expected `>` after qualified trait")?;
            self.expect(
                &TokenKind::ColonColon,
                "expected `::` after qualified trait",
            )?;
            let (name, _) = self.expect_identifier("expected associated type after `::`")?;
            let mut arguments = Vec::new();
            if self.take(&TokenKind::Less).is_some() {
                loop {
                    arguments.push(self.type_annotation()?);
                    if self.take(&TokenKind::Comma).is_none() || self.check(&TokenKind::Greater) {
                        break;
                    }
                }
                self.expect(&TokenKind::Greater, "expected `>` after type arguments")?;
            }
            return Ok(Type::Associated {
                base: Box::new(base),
                trait_name: Some(trait_name),
                trait_arguments,
                name,
                arguments,
            });
        }
        if self.take(&TokenKind::Ampersand).is_some() {
            let mutable = self.take(&TokenKind::Mut).is_some();
            let inner_context = if mutable {
                UnsizedContext::MutableRef
            } else {
                UnsizedContext::SharedRef
            };
            return Ok(Type::Reference {
                mutable,
                inner: Box::new(self.type_annotation_inner(inner_context)?),
            });
        }

        if self.take(&TokenKind::LeftParen).is_some() {
            if self.take(&TokenKind::RightParen).is_some() {
                return Ok(Type::Unit);
            }
            let mut elements = vec![self.type_annotation()?];
            if self.take(&TokenKind::Comma).is_none() {
                return Err(self.error_here("tuple types require a trailing comma"));
            }
            while !self.check(&TokenKind::RightParen) {
                elements.push(self.type_annotation()?);
                if self.take(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            self.expect(&TokenKind::RightParen, "expected `)` after tuple type")?;
            return Ok(Type::Tuple(elements));
        }

        if self.take(&TokenKind::LeftBracket).is_some() {
            let element = self.type_annotation()?;
            if self.take(&TokenKind::RightBracket).is_some() {
                if unsized_context == UnsizedContext::None {
                    return Err(self.error_here("slice types must be borrowed as `&[T]`"));
                }
                return Ok(Type::Slice(Box::new(element)));
            }
            self.expect(&TokenKind::Semicolon, "expected `;` before array length")?;
            let token = self.advance().clone();
            if let TokenKind::Identifier(name) = &token.kind {
                let parameter = self
                    .generic_scopes
                    .iter()
                    .rev()
                    .flatten()
                    .find(|parameter| parameter.name == *name && parameter.is_const);
                let Some(parameter) = parameter else {
                    return Err(ParseError {
                        message: format!(
                            "array length `{name}` must be a declared const usize parameter"
                        ),
                        span: token.span,
                    });
                };
                self.type_references.push(TypeReference {
                    name: name.clone(),
                    path: vec![name.clone()],
                    is_qualifier: false,
                    span: token.span,
                    definition_span: Some(parameter.span),
                    is_builtin: false,
                    arguments: Vec::new(),
                });
                self.expect(&TokenKind::RightBracket, "expected `]` after array type")?;
                return Ok(Type::ArrayParameter {
                    element: Box::new(element),
                    length: name.clone(),
                });
            }
            let length = match token.kind {
                TokenKind::Integer(length) => usize::try_from(length).ok(),
                TokenKind::Usize(length) => Some(length),
                _ => None,
            }
            .ok_or_else(|| ParseError {
                message: "array length must be a non-negative usize literal".into(),
                span: token.span,
            })?;
            self.expect(&TokenKind::RightBracket, "expected `]` after array type")?;
            return Ok(Type::Array {
                element: Box::new(element),
                length,
            });
        }

        if self.take(&TokenKind::Fn).is_some() {
            self.expect(
                &TokenKind::LeftParen,
                "expected `(` after `fn` in function type",
            )?;
            let mut parameters = Vec::new();
            if !self.check(&TokenKind::RightParen) {
                loop {
                    parameters.push(self.type_annotation()?);
                    if self.take(&TokenKind::Comma).is_none() {
                        break;
                    }
                }
            }
            self.expect(
                &TokenKind::RightParen,
                "expected `)` after function parameter types",
            )?;
            self.expect(
                &TokenKind::Arrow,
                "expected `->` after function parameter types",
            )?;
            let return_type = self.type_annotation()?;
            return Ok(Type::function(parameters, return_type));
        }

        let (name, name_span) = self.expect_path_segment("expected type name")?;
        if name == "_" {
            if !self.capabilities.allow_signature_placeholders {
                return Err(ParseError {
                    message: "`_` type placeholders are reserved for trusted language packages"
                        .into(),
                    span: name_span,
                });
            }
            return Ok(Type::Unknown);
        }
        let generic_definition = self
            .generic_scopes
            .iter()
            .rev()
            .flatten()
            .find(|parameter| parameter.name == name && !parameter.is_const)
            .map(|parameter| parameter.span);
        let is_builtin = (self.capabilities.allow_signature_placeholders
            && crate::ast::is_builtin_signature_placeholder(&name))
            || matches!(
                name.as_str(),
                "bool"
                    | "i8"
                    | "i16"
                    | "i32"
                    | "i64"
                    | "i128"
                    | "isize"
                    | "u8"
                    | "u16"
                    | "u32"
                    | "u64"
                    | "u128"
                    | "usize"
                    | "f32"
                    | "f64"
                    | "char"
                    | "string"
                    | "str"
                    | "function"
                    | "Option"
                    | "Result"
                    | "Self"
                    | "Copy"
                    | "Clone"
                    | "Default"
                    | "Eq"
                    | "Hash"
                    | "BitFlags"
                    | "From"
                    | "Into"
                    | "TryFrom"
                    | "TryInto"
                    | "FromIterator"
                    | "Extend"
                    | "Iterator"
                    | "IntoIterator"
                    | "Range"
                    | "Vec"
                    | "HashMap"
                    | "HashSet"
                    | "HostHandle"
                    | "convert"
                    | "core"
                    | "std"
                    | "prelude"
            );
        let mut reference_index = self.type_references.len();
        self.type_references.push(TypeReference {
            name: name.clone(),
            path: vec![name.clone()],
            is_qualifier: false,
            span: name_span,
            definition_span: generic_definition,
            is_builtin,
            arguments: Vec::new(),
        });
        let parse_arguments = |parser: &mut Self| -> Result<Vec<Type>, ParseError> {
            let mut arguments = Vec::new();
            if parser.take(&TokenKind::Less).is_some() {
                loop {
                    arguments.push(parser.type_annotation()?);
                    if parser.take(&TokenKind::Comma).is_none() || parser.check(&TokenKind::Greater)
                    {
                        break;
                    }
                }
                parser.expect(&TokenKind::Greater, "expected `>` after type arguments")?;
            }
            Ok(arguments)
        };

        match name.as_str() {
            "int" => Err(ParseError {
                message: "built-in type `int` was removed; use an explicit integer type such as `i32` or `i64`".into(),
                span: name_span,
            }),
            "float" => Err(ParseError {
                message: "built-in type `float` was removed; use `f32` or `f64`".into(),
                span: name_span,
            }),
            "str" => match unsized_context {
                UnsizedContext::SharedRef | UnsizedContext::ImplTarget => Ok(Type::Str),
                UnsizedContext::MutableRef => Err(ParseError {
                    message:
                        "mutable string slices `&mut str` are not supported; use `&str` or `&mut string`"
                            .into(),
                    span: name_span,
                }),
                UnsizedContext::None | UnsizedContext::TraitBound => Err(ParseError {
                    message: "string slice type `str` must be borrowed as `&str`".into(),
                    span: name_span,
                }),
            },
            name if Type::from_primitive_name(name).is_some() => {
                Ok(Type::from_primitive_name(name).expect("primitive name was checked"))
            }
            "function" => Ok(Type::opaque_function()),
            _ => {
                if generic_definition.is_some() || (name == "Self" && self.check(&TokenKind::ColonColon)) {
                    let base = if name == "Self" { Type::named(name) } else { Type::Variable(name) };
                    if self.take(&TokenKind::ColonColon).is_some() {
                        let (associated, _) =
                            self.expect_identifier("expected associated type after `::`")?;
                        let arguments = parse_arguments(self)?;
                        return Ok(Type::Associated {
                            base: Box::new(base),
                            trait_name: None,
                            trait_arguments: Vec::new(),
                            name: associated,
                            arguments,
                        });
                    }
                    return Ok(base);
                }
                let mut path = vec![name];
                while self.take(&TokenKind::ColonColon).is_some() {
                    self.type_references[reference_index].is_qualifier = true;
                    let (segment, span) =
                        self.expect_path_segment("expected type name after `::`")?;
                    let builtin_path = matches!(
                        path.first().map(String::as_str),
                        Some("core" | "std" | "prelude")
                    );
                    self.type_references.push(TypeReference {
                        name: segment.clone(),
                        path: path.iter().cloned().chain([segment.clone()]).collect(),
                        is_qualifier: false,
                        span,
                        definition_span: None,
                        is_builtin: builtin_path,
                        arguments: Vec::new(),
                    });
                    reference_index = self.type_references.len() - 1;
                    path.push(segment);
                }
                let (arguments, bindings) = if unsized_context == UnsizedContext::TraitBound {
                    let mut arguments = Vec::new();
                    let mut bindings: Vec<(String, Type)> = Vec::new();
                    if self.take(&TokenKind::Less).is_some() {
                        loop {
                            let is_binding = matches!(self.peek().kind, TokenKind::Identifier(_))
                                && self
                                    .stream
                                    .cursor_at(self.position + 1)
                                    .peek()
                                    .is_some_and(|token| token.kind == TokenKind::Equal);
                            if is_binding {
                                let (assoc, assoc_span) =
                                    self.expect_identifier("expected associated type name")?;
                                self.expect(&TokenKind::Equal, "expected `=` in associated type binding")?;
                                let ty = self.type_annotation_inner(UnsizedContext::ImplTarget)?;
                                if bindings.iter().any(|(existing, _)| existing == &assoc) {
                                    return Err(ParseError {
                                        message: format!(
                                            "duplicate associated type binding `{assoc}`"
                                        ),
                                        span: assoc_span,
                                    });
                                }
                                bindings.push((assoc, ty));
                            } else {
                                if !bindings.is_empty() {
                                    return Err(self.error_here(
                                        "positional type arguments must precede associated type bindings",
                                    ));
                                }
                                arguments.push(self.type_annotation()?);
                            }
                            if self.take(&TokenKind::Comma).is_none()
                                || self.check(&TokenKind::Greater)
                            {
                                break;
                            }
                        }
                        self.expect(&TokenKind::Greater, "expected `>` after type arguments")?;
                    }
                    (arguments, bindings)
                } else {
                    (parse_arguments(self)?, Vec::new())
                };
                self.type_references[reference_index].arguments = arguments.clone();
                let base = if bindings.is_empty() {
                    Type::Named {
                        name: path.join("::"),
                        arguments,
                    }
                } else {
                    Type::ConstrainedTrait {
                        name: path.join("::"),
                        arguments,
                        bindings,
                    }
                };
                Ok(base)
            }
        }
    }
}
