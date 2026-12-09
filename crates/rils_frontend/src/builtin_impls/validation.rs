//! A source template must supply the same contract as a real trait implementation.
use std::collections::HashSet;

use super::*;

pub(super) fn validate(implementation: &BuiltinImpl) -> Result<(), String> {
    let Some(trait_type) = &implementation.trait_type else {
        if !implementation.associated_types.is_empty() {
            return Err("inherent source implementation cannot declare associated types".into());
        }
        if matches!(
            implementation.target,
            Type::Variable(_) | Type::BoundVariable { .. } | Type::Unknown
        ) {
            return Err(
                "inherent source implementation requires a concrete or parameterized type target"
                    .into(),
            );
        }
        let mut supplied_methods = HashSet::new();
        for method in &implementation.methods {
            if !supplied_methods.insert(method.name.as_str()) {
                return Err(format!("duplicate method `{}`", method.name));
            }
        }
        return Ok(());
    };
    let Type::Named { name, .. } = trait_type else {
        return Err("implementation requires a named trait".into());
    };
    let declaration = crate::standard_library::builtin_trait_name(name)
        .and_then(rils_builtins::builtin)
        .ok_or_else(|| format!("unknown exported trait `{name}`"))?;
    let source = declaration
        .source
        .ok_or_else(|| format!("trait `{name}` has no declaration source"))?;
    let tokens = crate::lex(source).map_err(|error| error.message)?;
    let program =
        rils_syntax::parser::parse_builtin_declarations(tokens).map_err(|error| error.message)?;
    let Some(Stmt::Trait {
        methods,
        associated_types,
        ..
    }) = program
        .statements
        .iter()
        .find(|statement| matches!(statement, Stmt::Trait { .. }))
    else {
        return Err(format!("trait `{name}` has no trait declaration"));
    };
    let mut supplied_methods = HashSet::new();
    for method in &implementation.methods {
        if !supplied_methods.insert(method.name.as_str()) {
            return Err(format!("duplicate method `{}`", method.name));
        }
        let Some(declared) = methods.iter().find(|declared| declared.name == method.name) else {
            return Err(format!("unknown method `{}`", method.name));
        };
        let expected_receiver = declared_receiver_mode(&declared.parameters);
        if super::receiver_mode(method) != expected_receiver {
            return Err(format!(
                "source implementation method `{}` receiver mode does not match trait declaration",
                method.name
            ));
        }
    }
    for method in methods {
        let has_native_default = declaration
            .member(&method.name)
            .is_some_and(|member| !member.required && member.native_bridge);
        if method.body.is_none()
            && !has_native_default
            && !supplied_methods.contains(method.name.as_str())
        {
            return Err(format!("missing required method `{}`", method.name));
        }
    }
    let mut supplied_types = HashSet::new();
    for associated in &implementation.associated_types {
        if !supplied_types.insert(associated.name.as_str()) {
            return Err(format!("duplicate associated type `{}`", associated.name));
        }
        if !associated_types
            .iter()
            .any(|declared| declared.name == associated.name)
        {
            return Err(format!("unknown associated type `{}`", associated.name));
        }
        if associated.value.is_none() {
            return Err(format!(
                "missing associated type value `{}`",
                associated.name
            ));
        }
    }
    for associated in associated_types {
        if associated.value.is_none() && !supplied_types.contains(associated.name.as_str()) {
            return Err(format!(
                "missing required associated type `{}`",
                associated.name
            ));
        }
    }
    Ok(())
}

fn declared_receiver_mode(
    parameters: &[crate::ast::Parameter],
) -> Option<rils_builtins::ReceiverMode> {
    let receiver = parameters
        .first()
        .filter(|parameter| parameter.name == "self")?;
    Some(match receiver.type_annotation.as_ref() {
        Some(Type::Reference { mutable: true, .. }) => rils_builtins::ReceiverMode::Mutable,
        Some(Type::Reference { mutable: false, .. }) => rils_builtins::ReceiverMode::Shared,
        _ => rils_builtins::ReceiverMode::Owned,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/builtin_impl_validation.rs"]
mod tests;
