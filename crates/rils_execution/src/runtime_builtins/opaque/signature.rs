//! Resolve exact native declarations before consuming any call arguments.

use std::collections::HashMap;

use rils_builtins::{BuiltinDeclaration, BuiltinMember};
use rils_frontend::standard_library::resolve_member_pattern;
use rils_native::OpaqueNative;

use crate::{Type, types::infer_generic_arguments, value::storage::storage_type};

pub(super) struct Signature {
    pub(super) owner: Type,
    pub(super) parameters: Vec<Type>,
    pub(super) result: Type,
}

pub(super) fn member<R: OpaqueNative>(
    symbol: &str,
) -> Result<(&'static BuiltinDeclaration, &'static BuiltinMember), String> {
    let (owner, member) = rils_builtins::native_member_owner(symbol)
        .ok_or_else(|| format!("native symbol `{symbol}` has no declaration"))?;
    if owner.path != R::NAME || owner.type_parameters.len() != R::PARAMETERS {
        return Err(format!(
            "native symbol `{symbol}` does not belong to `{}`",
            R::NAME
        ));
    }
    Ok((owner, member))
}

pub(super) fn validate_arity(
    member: &BuiltinMember,
    actual: usize,
    has_receiver: bool,
) -> Result<(), String> {
    if has_receiver != member.receiver.is_some() {
        return Err("opaque call receiver does not match its declaration".into());
    }
    let signature = member
        .signature
        .ok_or("opaque member has no callable signature")?;
    let expected = signature.parameters.len() + usize::from(has_receiver);
    if signature.variadic || actual != expected {
        return Err(format!(
            "opaque native method `{}` expects {expected} arguments, found {actual}",
            member.name
        ));
    }
    Ok(())
}

impl Signature {
    pub(super) fn resolve<R: OpaqueNative>(
        owner: &BuiltinDeclaration,
        member: &BuiltinMember,
        receiver: Option<&Type>,
        arguments: &[Type],
        expected: Option<&Type>,
    ) -> Result<Self, String> {
        let signature = member
            .signature
            .ok_or("opaque member has no callable signature")?;
        let generics = owner
            .type_parameters
            .iter()
            .chain(member.type_parameters)
            .map(|name| (*name, Type::Variable((*name).into())))
            .collect::<HashMap<_, _>>();
        let self_type = Type::Named {
            name: owner.path.into(),
            arguments: owner
                .type_parameters
                .iter()
                .map(|name| Type::Variable((*name).into()))
                .collect(),
        };
        let parameters = signature
            .parameters
            .iter()
            .map(|pattern| storage_type(&resolve_member_pattern(*pattern, &self_type, &generics)))
            .collect::<Vec<_>>();
        let result = storage_type(&resolve_member_pattern(
            signature.result,
            &self_type,
            &generics,
        ));
        let mut bindings = HashMap::new();
        if let Some(receiver) = receiver {
            infer_generic_arguments(&self_type, &storage_type(receiver), &mut bindings)?;
        }
        if let Some(expected) = expected {
            infer_generic_arguments(&result, &storage_type(expected), &mut bindings)?;
        }
        for (parameter, argument) in parameters.iter().zip(arguments) {
            infer_generic_arguments(parameter, &storage_type(argument), &mut bindings)?;
        }
        let resolved = Self {
            owner: self_type.substitute(&bindings),
            parameters: parameters
                .iter()
                .map(|ty| ty.substitute(&bindings))
                .collect(),
            result: result.substitute(&bindings),
        };
        R::layout(&resolved.owner)?;
        if resolved.parameters.iter().any(|ty| !ty.is_concrete_type())
            || !resolved.result.is_concrete_type()
        {
            return Err(format!(
                "cannot infer the complete native signature of `{}::{}`",
                owner.path, member.name
            ));
        }
        Ok(resolved)
    }
}
