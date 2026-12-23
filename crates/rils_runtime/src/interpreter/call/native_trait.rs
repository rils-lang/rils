//! Resolve concrete native trait implementations before consuming an argument frame.

use super::*;

pub(super) fn owned_symbol(
    callee: &Value,
    arguments: &[Value],
    span: Span,
) -> Result<Option<&'static str>, RuntimeError> {
    let Some(selector) = callee.as_callable::<crate::value::TraitMethodSelector>() else {
        return Ok(None);
    };
    let Type::Named { name, .. } = &selector.trait_name else {
        return Ok(None);
    };
    let Some(trait_name) = rils_frontend::standard_library::builtin_trait_name(name) else {
        return Ok(None);
    };
    let Some(actual) = arguments.first().and_then(Type::of_value) else {
        return Ok(None);
    };
    let member = rils_frontend::standard_library::builtin_trait_member_for_type(
        &actual,
        trait_name,
        &selector.method_name,
    )
    .or_else(|| {
        let trait_member = rils_builtins::builtin(trait_name)
            .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
            .and_then(|declaration| declaration.member(&selector.method_name))?;
        (!trait_member.required
            && trait_member.native_bridge
            && super::super::type_check::type_implements_trait(
                &actual,
                trait_name,
                &selector.environment,
            ))
        .then_some(trait_member)
    });
    let Some(member) = member else {
        return Ok(None);
    };
    if member.receiver != Some(rils_builtins::ReceiverMode::Owned) {
        return Ok(None);
    }
    if let Some(expected) = &selector.target {
        let expected = expand_type_aliases(expected, &selector.environment, span)?;
        if !matches!(expected, Type::Variable(_) | Type::Unknown)
            && merge_types(&expected, &actual).is_none()
        {
            return Err(RuntimeError::new(
                format!("qualified trait method expects `{expected}`, found `{actual}`"),
                span,
            ));
        }
    }
    Ok(member.native_symbol)
}
