//! Bind declaration signatures before any native argument is consumed.
use std::collections::HashMap;

use rils_frontend::standard_library::resolve_member_pattern;

use crate::{Type, types::infer_generic_arguments, value::storage::storage_type};

pub(super) struct Signature {
    pub(super) owner: Type,
    pub(super) parameters: Vec<Type>,
    pub(super) result: Type,
}

impl Signature {
    pub(super) fn resolve(
        owner: &rils_builtins::BuiltinDeclaration,
        member: &rils_builtins::BuiltinMember,
        arguments: &[Type],
        expected: Option<&Type>,
    ) -> Result<Self, String> {
        let symbol = member.native_symbol.ok_or("native member has no symbol")?;
        let signature = member.signature.ok_or("native member has no signature")?;
        let offset = usize::from(member.receiver.is_some());
        let arity = signature.parameters.len() + offset;
        if signature.variadic || arguments.len() != arity {
            return Err(format!(
                "native method `{symbol}` expects {arity} arguments, found {}",
                arguments.len()
            ));
        }
        let generics = owner
            .type_parameters
            .iter()
            .chain(member.type_parameters)
            .map(|name| (*name, Type::Variable((*name).into())))
            .collect::<HashMap<_, _>>();
        let owner_arguments = owner
            .type_parameters
            .iter()
            .map(|name| Type::Variable((*name).into()))
            .collect::<Vec<_>>();
        let owner_type =
            Type::from_builtin_name(owner.path, &owner_arguments).unwrap_or_else(|| Type::Named {
                name: owner.path.into(),
                arguments: owner_arguments,
            });
        let parameters = signature
            .parameters
            .iter()
            .map(|pattern| storage_type(&resolve_member_pattern(*pattern, &owner_type, &generics)))
            .collect::<Vec<_>>();
        let result = storage_type(&resolve_member_pattern(
            signature.result,
            &owner_type,
            &generics,
        ));
        let mut bindings = HashMap::new();
        if member.receiver.is_some() {
            let actual = match &arguments[0] {
                Type::Reference { inner, .. } => inner.as_ref(),
                ty => ty,
            };
            infer_generic_arguments(&owner_type, &storage_type(actual), &mut bindings).map_err(
                |message| format!("native method expects {owner_type}, found {actual}: {message}"),
            )?;
        }
        if let Some(expected) = expected {
            infer_generic_arguments(&result, &storage_type(expected), &mut bindings)
                .map_err(|message| format!("type mismatch: {message}"))?;
        }
        for (parameter, argument) in parameters.iter().zip(&arguments[offset..]) {
            if let Type::Function {
                parameters,
                return_type,
            } = parameter
            {
                // Embedding call targets may leave their signature opaque. A
                // typed script callable contributes only concrete parts of its own
                // signature; its generic variables belong to another scope.
                if let Type::Function {
                    parameters: actual,
                    return_type: actual_return,
                } = argument
                {
                    if let (Some(parameters), Some(actual)) = (parameters, actual) {
                        if parameters.len() != actual.len() {
                            return Err(
                                "type mismatch: native callback argument count differs".into()
                            );
                        }
                        for (parameter, actual) in parameters.iter().zip(actual) {
                            if actual.is_concrete_type() {
                                infer_generic_arguments(parameter, actual, &mut bindings)
                                    .map_err(|message| format!("type mismatch: {message}"))?;
                            }
                        }
                    }
                    if actual_return.is_concrete_type() {
                        infer_generic_arguments(return_type, actual_return, &mut bindings)
                            .map_err(|message| format!("type mismatch: {message}"))?;
                    }
                }
            } else if matches!(
                parameter,
                Type::Reference {
                    mutable: false,
                    inner
                } if **inner == Type::Str
            ) && matches!(
                argument,
                Type::Reference { inner, .. } if matches!(inner.as_ref(), Type::Str | Type::String)
            ) {
                // `&str` accepts string slices and auto-coerced `&string` / `&mut string`.
            } else {
                infer_generic_arguments(parameter, &storage_type(argument), &mut bindings)
                    .map_err(|message| format!("type mismatch: {message}"))?;
            }
        }
        let resolved = Self {
            owner: owner_type.substitute(&bindings),
            parameters: parameters
                .iter()
                .map(|ty| ty.substitute(&bindings))
                .collect(),
            result: result.substitute(&bindings),
        };
        if !resolved.owner.is_concrete_type()
            || !resolved.result.is_concrete_type()
            || resolved.parameters.iter().any(|ty| !ty.is_concrete_type())
        {
            return Err(format!(
                "cannot infer the complete native signature of `{symbol}`"
            ));
        }
        Ok(resolved)
    }
}
