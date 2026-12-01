//! User-source parsing with derive handlers registered by the Rust standard library.

pub use rils_syntax::parser::{ParseCapabilities, ParseError, parse_builtin_declarations};
use rils_syntax::{ast::Program, macros::NativeMacroDefinition, token::Token};

pub fn parse(tokens: Vec<Token>) -> Result<Program, ParseError> {
    parse_with_capabilities(
        tokens,
        rils_builtins::STANDARD_NATIVE_MACROS,
        ParseCapabilities::USER,
    )
}

pub fn parse_with_native_macros(
    tokens: Vec<Token>,
    native_macros: &[NativeMacroDefinition],
) -> Result<Program, ParseError> {
    parse_with_capabilities(tokens, native_macros, ParseCapabilities::USER)
}

pub fn parse_with_capabilities(
    tokens: Vec<Token>,
    native_macros: &[NativeMacroDefinition],
    capabilities: ParseCapabilities,
) -> Result<Program, ParseError> {
    parse_source_tokens(tokens, native_macros, capabilities, None)
}

/// Current-revision editor view. Compilation and diagnostics use the strict entry points.
pub fn parse_for_editor(
    tokens: Vec<Token>,
    source: crate::SourceId,
    text: &str,
    capabilities: ParseCapabilities,
) -> Result<Program, ParseError> {
    parse_source_tokens(
        tokens,
        rils_builtins::STANDARD_NATIVE_MACROS,
        capabilities,
        Some((source, text)),
    )
}

fn parse_source_tokens(
    tokens: Vec<Token>,
    native_macros: &[NativeMacroDefinition],
    capabilities: ParseCapabilities,
    editor: Option<(crate::SourceId, &str)>,
) -> Result<Program, ParseError> {
    let source_tokens = tokens.clone();
    let mut program = if let Some(source) = editor {
        rils_syntax::parser::parse_for_editor(
            tokens,
            native_macros,
            rils_builtins::NATIVE_DERIVES,
            capabilities,
            source,
        )
    } else {
        rils_syntax::parser::parse_with_native_macros_and_derives(
            tokens,
            native_macros,
            rils_builtins::NATIVE_DERIVES,
            capabilities,
        )
    }?;
    crate::trait_defaults::expand(&mut program, &source_tokens);
    Ok(program)
}
