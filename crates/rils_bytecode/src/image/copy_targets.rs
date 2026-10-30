//! Decode exact Copy targets from the existing trait table, before VM setup.
use super::*;

pub(super) fn targets(module: &BytecodeModule) -> Result<Vec<Type>, BytecodeError> {
    module
        .trait_implementations
        .iter()
        .filter(|entry| entry.trait_name == "Copy")
        .map(|entry| target(module, &entry.target, &entry.trait_name))
        .collect()
}

pub(super) fn target(
    module: &BytecodeModule,
    text: &str,
    trait_name: &str,
) -> Result<Type, BytecodeError> {
    let invalid = || {
        BytecodeError::new(
            format!("{trait_name} implementation references an invalid or unknown type"),
            Span::default(),
        )
    };
    // Old images can declare unconditional generic markers. Keep their symbolic
    // target, so the verifier still checks every field without assumptions.
    for definition in &module.types {
        let (name, parameters) = match definition {
            RuntimeType::Struct(value) => (&value.name, &value.generic_parameters),
            RuntimeType::Enum(value) => (&value.name, &value.generic_parameters),
        };
        if name == text {
            return Ok(Type::Named {
                name: name.clone(),
                arguments: parameters
                    .iter()
                    .map(|parameter| Type::Variable(parameter.name.clone()))
                    .collect(),
            });
        }
    }
    // These strings are untrusted input. Bound both the input and recursive
    // type syntax before invoking the declaration parser (no macros/derives).
    if text.len() > 65536 {
        return Err(invalid());
    }
    let mut depth = 0usize;
    let mut references = 0usize;
    let mut previous = '\0';
    for character in text.chars() {
        match character {
            '<' | '(' | '[' => {
                depth += 1;
                if depth > 64 {
                    return Err(invalid());
                }
            }
            '>' if previous == '-' => {}
            '>' | ')' | ']' => depth = depth.saturating_sub(1),
            '&' => {
                references += 1;
                if references > 64 {
                    return Err(invalid());
                }
            }
            '{' | '}' | '!' | '#' | '"' | '\'' => return Err(invalid()),
            _ => {}
        }
        previous = character;
    }
    let tokens = rils_frontend::lexer::lex(&format!("type __CopyTarget = {text};"))
        .map_err(|_| invalid())?;
    if tokens
        .iter()
        .filter(|token| matches!(token.kind, rils_frontend::token::TokenKind::Fn))
        .count()
        > 64
    {
        return Err(invalid());
    }
    let program =
        rils_frontend::parser::parse_builtin_declarations(tokens).map_err(|_| invalid())?;
    let [crate::ast::Stmt::TypeAlias { target, .. }] = program.statements.as_slice() else {
        return Err(invalid());
    };
    let Type::Named { name, arguments } = target else {
        return Err(invalid());
    };
    if !target.is_concrete_type()
        || target.to_string() != text
        || !module.types.iter().any(|definition| match definition {
            RuntimeType::Struct(value) => {
                value.name == *name && value.generic_parameters.len() == arguments.len()
            }
            RuntimeType::Enum(value) => {
                value.name == *name && value.generic_parameters.len() == arguments.len()
            }
        })
    {
        return Err(invalid());
    }
    Ok(target.clone())
}
