mod declaration;
mod expression;
mod pattern;
mod support;
mod trusted;
mod type_annotation;

use crate::cursor::TokenStream;
use crate::{
    ast::{
        AssociatedType, Attribute, BinaryOp, BindingKind, Block, EnumVariant, Expr,
        GenericParameter, ImplMethod, Literal, LogicalOp, MacroSymbol, MatchArm, NamedField,
        Parameter, Pattern, Program, Stmt, TraitMethod, TypeReference, UnaryOp, UseImport,
        UseImportKind, Visibility,
    },
    source::Span,
    token::{Token, TokenKind},
    token_tree::{Delimiter, TokenTree},
    types::Type,
};

#[derive(Clone, Debug, PartialEq)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
}

/// Controls parser behavior that is reserved for trusted language packages.
/// User source uses [`ParseCapabilities::USER`]; the standard library loader
/// opts into the additional declaration shapes it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseCapabilities {
    /// Treat package function bodies as compiler/runtime-provided declarations.
    pub declaration_only_bodies: bool,
    pub allow_builtin_attributes: bool,
    pub allow_signature_placeholders: bool,
}

impl ParseCapabilities {
    pub const USER: Self = Self {
        declaration_only_bodies: false,
        allow_builtin_attributes: false,
        allow_signature_placeholders: false,
    };
    pub const STANDARD_LIBRARY: Self = Self {
        declaration_only_bodies: true,
        allow_builtin_attributes: true,
        allow_signature_placeholders: true,
    };
}

pub fn parse(tokens: Vec<Token>) -> Result<Program, ParseError> {
    parse_with_capabilities(tokens, &[], ParseCapabilities::USER)
}

pub fn parse_with_native_macros(
    tokens: Vec<Token>,
    native_macros: &[crate::macros::NativeMacroDefinition],
) -> Result<Program, ParseError> {
    parse_with_capabilities(tokens, native_macros, ParseCapabilities::USER)
}

pub fn parse_with_native_macros_and_derives(
    tokens: Vec<Token>,
    native_macros: &[crate::macros::NativeMacroDefinition],
    native_derives: &[crate::derive::NativeDeriveDefinition],
    capabilities: ParseCapabilities,
) -> Result<Program, ParseError> {
    parse_internal(tokens, native_macros, native_derives, capabilities, None)
}

/// Parse a temporary editor view with statement terminators at source line boundaries.
pub fn parse_for_editor(
    tokens: Vec<Token>,
    native_macros: &[crate::macros::NativeMacroDefinition],
    native_derives: &[crate::derive::NativeDeriveDefinition],
    capabilities: ParseCapabilities,
    source: (crate::source::SourceId, &str),
) -> Result<Program, ParseError> {
    parse_internal(
        tokens,
        native_macros,
        native_derives,
        capabilities,
        Some(source),
    )
}

/// Parses trusted standard-library declarations, whose callback signatures may
/// contain lexical reference parameters without constructing an owned reference value.
pub fn parse_builtin_declarations(tokens: Vec<Token>) -> Result<Program, ParseError> {
    parse_with_capabilities(tokens, &[], ParseCapabilities::STANDARD_LIBRARY)
}

pub fn parse_with_capabilities(
    tokens: Vec<Token>,
    native_macros: &[crate::macros::NativeMacroDefinition],
    capabilities: ParseCapabilities,
) -> Result<Program, ParseError> {
    parse_internal(tokens, native_macros, &[], capabilities, None)
}

fn parse_internal(
    tokens: Vec<Token>,
    native_macros: &[crate::macros::NativeMacroDefinition],
    native_derives: &[crate::derive::NativeDeriveDefinition],
    capabilities: ParseCapabilities,
    editor_source: Option<(crate::source::SourceId, &str)>,
) -> Result<Program, ParseError> {
    let expansion = crate::macros::expand(tokens, native_macros, editor_source.is_some())?;
    let stream = TokenStream::new(expansion.tokens).map_err(|span| ParseError {
        message: "unterminated delimited token tree".into(),
        span,
    })?;
    let mut parser = Parser::new(&stream, expansion.macros, capabilities);
    parser.editor_source = editor_source;
    let mut program = parser.parse_program()?;
    if capabilities.allow_builtin_attributes {
        trusted::record_declarations(&mut program);
    }
    if capabilities.declaration_only_bodies {
        trusted::mark_bodies(&mut program.statements);
    }
    if !capabilities.allow_builtin_attributes {
        crate::derive::expand_with(&mut program, native_derives)?;
    }
    Ok(program)
}

fn scalar_literal(kind: &TokenKind) -> Option<Literal> {
    Some(match kind {
        TokenKind::I8(value) => Literal::I8(*value),
        TokenKind::I16(value) => Literal::I16(*value),
        TokenKind::I32(value) => Literal::I32(*value),
        TokenKind::I64(value) => Literal::I64(*value),
        TokenKind::I128(value) => Literal::I128(*value),
        TokenKind::Isize(value) => Literal::Isize(*value),
        TokenKind::U8(value) => Literal::U8(*value),
        TokenKind::U16(value) => Literal::U16(*value),
        TokenKind::U32(value) => Literal::U32(*value),
        TokenKind::U64(value) => Literal::U64(*value),
        TokenKind::U128(value) => Literal::U128(*value),
        TokenKind::Usize(value) => Literal::Usize(*value),
        TokenKind::F32(value) => Literal::F32(*value),
        TokenKind::F64(value) => Literal::F64(*value),
        TokenKind::Char(value) => Literal::Char(*value),
        TokenKind::Integer(value) => Literal::Integer(*value),
        TokenKind::Float(value) => Literal::Float(*value),
        _ => return None,
    })
}

fn negated_scalar_literal(kind: &TokenKind) -> Option<Literal> {
    Some(match kind {
        TokenKind::I8(value) => Literal::I8(value.checked_neg()?),
        TokenKind::I16(value) => Literal::I16(value.checked_neg()?),
        TokenKind::I32(value) => Literal::I32(value.checked_neg()?),
        TokenKind::I64(value) => Literal::I64(value.checked_neg()?),
        TokenKind::I128(value) => Literal::I128(value.checked_neg()?),
        TokenKind::Isize(value) => Literal::Isize(value.checked_neg()?),
        TokenKind::F32(value) => Literal::F32(-value),
        TokenKind::F64(value) => Literal::F64(-value),
        TokenKind::Integer(value) => Literal::Integer(value.checked_neg()?),
        TokenKind::SignedMinMagnitude(None) => Literal::Integer(i128::MIN),
        TokenKind::SignedMinMagnitude(Some(crate::types::IntegerType::I8)) => Literal::I8(i8::MIN),
        TokenKind::SignedMinMagnitude(Some(crate::types::IntegerType::I16)) => {
            Literal::I16(i16::MIN)
        }
        TokenKind::SignedMinMagnitude(Some(crate::types::IntegerType::I32)) => {
            Literal::I32(i32::MIN)
        }
        TokenKind::SignedMinMagnitude(Some(crate::types::IntegerType::I64)) => {
            Literal::I64(i64::MIN)
        }
        TokenKind::SignedMinMagnitude(Some(crate::types::IntegerType::I128)) => {
            Literal::I128(i128::MIN)
        }
        TokenKind::SignedMinMagnitude(Some(crate::types::IntegerType::Isize)) => {
            Literal::Isize(isize::MIN)
        }
        TokenKind::Float(value) => Literal::Float(-value),
        _ => return None,
    })
}

fn signed_min_out_of_range_message(ty: Option<crate::types::IntegerType>) -> String {
    match ty {
        Some(ty) => format!("{ty} literal is out of range"),
        None => "integer literal is out of range".into(),
    }
}

pub(crate) fn is_expression_fragment_stream(stream: &TokenStream) -> bool {
    if stream.trees().is_empty() {
        return false;
    }
    let masked = mask_macro_invocations(stream.trees());
    let masked = TokenStream::from_trees(&masked);
    let mut parser = Parser::new(&masked, Vec::new(), ParseCapabilities::USER);
    parser.expression().is_ok() && parser.is_at_end()
}

fn mask_macro_invocations(trees: &[TokenTree]) -> Vec<TokenTree> {
    let mut output = Vec::new();
    let mut current = 0;
    while current < trees.len() {
        if let Some(
            [
                TokenTree::Token(Token {
                    kind: TokenKind::Identifier(_),
                    span,
                }),
                TokenTree::Token(Token {
                    kind: TokenKind::Bang,
                    ..
                }),
                TokenTree::Group {
                    delimiter,
                    open,
                    close,
                    ..
                },
            ],
        ) = trees.get(current..current + 3)
        {
            let placeholder =
                TokenTree::Token(Token::new(TokenKind::I32(0), span.merge(close.span)));
            if *delimiter == Delimiter::Brace {
                output.push(TokenTree::Group {
                    delimiter: Delimiter::Brace,
                    open: open.clone(),
                    children: Box::new([placeholder]),
                    close: close.clone(),
                });
            } else {
                output.push(placeholder);
            }
            current += 3;
            continue;
        }
        match &trees[current] {
            TokenTree::Group {
                delimiter,
                open,
                children,
                close,
            } => output.push(TokenTree::Group {
                delimiter: *delimiter,
                open: open.clone(),
                children: mask_macro_invocations(children).into_boxed_slice(),
                close: close.clone(),
            }),
            tree => output.push(tree.clone()),
        }
        current += 1;
    }
    output
}

struct Parser<'a> {
    stream: &'a TokenStream,
    editor_source: Option<(crate::source::SourceId, &'a str)>,
    position: usize,
    generic_scopes: Vec<Vec<GenericParameter>>,
    type_references: Vec<TypeReference>,
    macros: Vec<MacroSymbol>,
    loop_depth: usize,
    block_depth: usize,
    allow_empty_record_literal: bool,
    allow_record_literal: bool,
    fallback_token: Token,
    capabilities: ParseCapabilities,
}

impl<'a> Parser<'a> {
    pub(super) fn is_at_end(&self) -> bool {
        self.stream.cursor_at(self.position).is_at_end()
    }

    fn new(
        stream: &'a TokenStream,
        macros: Vec<MacroSymbol>,
        capabilities: ParseCapabilities,
    ) -> Self {
        Self {
            stream,
            editor_source: None,
            position: 0,
            generic_scopes: Vec::new(),
            type_references: Vec::new(),
            macros,
            loop_depth: 0,
            block_depth: 0,
            allow_empty_record_literal: false,
            allow_record_literal: true,
            fallback_token: Token::new(TokenKind::Identifier(String::new()), Span::new(0, 0)),
            capabilities,
        }
    }

    fn parse_program(mut self) -> Result<Program, ParseError> {
        let mut statements = Vec::new();
        while !self.is_at_end() {
            statements.push(self.statement()?);
        }
        Ok(Program {
            language_declaration_spans: Vec::new(),
            statements,
            type_references: self.type_references,
            macros: self.macros,
            generated_sources: Vec::new(),
        })
    }

    fn statement(&mut self) -> Result<Stmt, ParseError> {
        if self.check(&TokenKind::Hash) {
            let attributes = self.attributes()?;
            let mut statement = self.statement()?;
            let target = match &mut statement {
                Stmt::Struct { attributes, .. }
                | Stmt::Enum { attributes, .. }
                | Stmt::Function { attributes, .. } => attributes,
                _ => {
                    return Err(ParseError {
                        message: "attributes are currently supported on structs and enums only"
                            .into(),
                        span: attributes[0].span,
                    });
                }
            };
            target.extend(attributes);
            return Ok(statement);
        }
        if self.block_depth > 0
            && matches!(
                self.peek().kind,
                TokenKind::Pub
                    | TokenKind::Const
                    | TokenKind::Static
                    | TokenKind::Mod
                    | TokenKind::Use
                    | TokenKind::Struct
                    | TokenKind::Enum
                    | TokenKind::Type
                    | TokenKind::Impl
                    | TokenKind::Trait
            )
        {
            return Err(ParseError {
                message: "this item declaration is only allowed at module scope".into(),
                span: self.peek().span,
            });
        }
        if let Some(token) = self.take(&TokenKind::Pub) {
            let visibility = self.visibility_after_pub()?;
            let mut statement = self.statement()?;
            match statement.visibility() {
                Some(Visibility::Private) => {
                    statement.set_visibility(visibility);
                }
                Some(_) => {
                    return Err(ParseError {
                        message: "visibility is already specified for this declaration".into(),
                        span: token.span,
                    });
                }
                None => {
                    return Err(ParseError {
                        message: "`pub` is only allowed on declarations, modules, and use items"
                            .into(),
                        span: token.span,
                    });
                }
            }
            merge_statement_start(&mut statement, token.span);
            return Ok(statement);
        }
        if let Some(token) = self.take(&TokenKind::Mod) {
            return self.module_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Use) {
            return self.use_statement(token.span);
        }
        if self.take(&TokenKind::Let).is_some() {
            return self.binding_statement(BindingKind::Local);
        }
        if self.take(&TokenKind::Const).is_some() {
            return self.binding_statement(BindingKind::Const(Visibility::Private));
        }
        if self.take(&TokenKind::Static).is_some() {
            return self.binding_statement(BindingKind::Static(Visibility::Private));
        }
        if let Some(token) = self.take(&TokenKind::Fn) {
            return self.function_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Struct) {
            return self.struct_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Enum) {
            return self.enum_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Type) {
            return self.type_alias_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Impl) {
            return self.impl_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Trait) {
            return self.trait_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::While) {
            return self.while_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Loop) {
            return self.loop_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::For) {
            return self.for_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Return) {
            return self.return_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Break) {
            return self.break_statement(token.span);
        }
        if let Some(token) = self.take(&TokenKind::Continue) {
            return self.continue_statement(token.span);
        }
        self.expression_statement()
    }

    fn attributes(&mut self) -> Result<Vec<Attribute>, ParseError> {
        let mut attributes = Vec::new();
        while let Some(hash) = self.take(&TokenKind::Hash) {
            self.expect(&TokenKind::LeftBracket, "expected `[` after `#`")?;
            let (first, _) = self.expect_identifier("expected attribute name")?;
            let mut path = vec![first];
            while self.take(&TokenKind::ColonColon).is_some() {
                path.push(self.expect_identifier("expected attribute path segment")?.0);
            }
            if path == ["compiler_internal"] && !self.capabilities.allow_builtin_attributes {
                return Err(ParseError {
                    message: "`compiler_internal` is reserved for trusted language packages".into(),
                    span: hash.span,
                });
            }
            let mut arguments = Vec::new();
            if self.take(&TokenKind::LeftParen).is_some() {
                if !self.check(&TokenKind::RightParen) {
                    loop {
                        let first = if self.capabilities.allow_builtin_attributes
                            && let TokenKind::Integer(value) = self.peek().kind
                        {
                            self.advance();
                            value.to_string()
                        } else {
                            self.expect_identifier("expected attribute argument")?.0
                        };
                        let mut argument = vec![first];
                        while self.take(&TokenKind::ColonColon).is_some() {
                            argument
                                .push(self.expect_identifier("expected attribute path segment")?.0);
                        }
                        arguments.push(argument);
                        if self.take(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                }
                self.expect(
                    &TokenKind::RightParen,
                    "expected `)` after attribute arguments",
                )?;
            }
            let right = self.expect(&TokenKind::RightBracket, "expected `]` after attribute")?;
            if path == ["compiler_internal"] && !arguments.is_empty() {
                return Err(ParseError {
                    message: "`compiler_internal` does not accept arguments".into(),
                    span: hash.span.merge(right.span),
                });
            }
            attributes.push(Attribute {
                path,
                arguments,
                span: hash.span.merge(right.span),
            });
        }
        Ok(attributes)
    }
}

fn merge_statement_start(statement: &mut Stmt, start: Span) {
    let span = match statement {
        Stmt::Module { span, .. }
        | Stmt::Use { span, .. }
        | Stmt::Function { span, .. }
        | Stmt::Struct { span, .. }
        | Stmt::Enum { span, .. }
        | Stmt::TypeAlias { span, .. }
        | Stmt::Trait { span, .. } => span,
        _ => return,
    };
    *span = start.merge(*span);
}

fn expression_path(expression: &Expr) -> Option<Vec<String>> {
    match expression {
        Expr::Variable { name, .. } => Some(vec![name.clone()]),
        Expr::Path { segments, .. } => Some(segments.clone()),
        _ => None,
    }
}

fn enum_variant_name(variant: &EnumVariant) -> &str {
    match variant {
        EnumVariant::Unit { name, .. }
        | EnumVariant::Tuple { name, .. }
        | EnumVariant::Record { name, .. } => name,
    }
}

#[cfg(test)]
#[path = "../tests/unit/parser.rs"]
mod tests;
