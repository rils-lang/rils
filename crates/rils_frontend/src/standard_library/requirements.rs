//! Method contracts derived from the same generated source exposed to tooling.
use super::*;
use crate::ast::{GenericParameter, Stmt};
use std::sync::OnceLock;

fn contracts() -> &'static HashMap<&'static str, Vec<GenericParameter>> {
    static CONTRACTS: OnceLock<HashMap<&'static str, Vec<GenericParameter>>> = OnceLock::new();
    CONTRACTS.get_or_init(|| {
        let mut result = HashMap::new();
        for owner in rils_builtins::BUILTINS {
            let Some(source) = owner.source else { continue };
            let program = crate::parser::parse_builtin_declarations(
                crate::lex(source).expect("generated method source must lex"),
            )
            .expect("generated method source must parse");
            for statement in program.statements {
                let Stmt::Impl {
                    generic_parameters,
                    methods,
                    trait_name,
                    ..
                } = statement
                else {
                    continue;
                };
                for method in methods {
                    let Some(symbol) = owner
                        .members
                        .iter()
                        .find(|member| {
                            member.name == method.name && member.trait_name == trait_name.as_deref()
                        })
                        .and_then(|member| member.native_symbol)
                    else {
                        continue;
                    };
                    let parameters = generic_parameters
                        .iter()
                        .cloned()
                        .chain(method.generic_parameters)
                        .filter(|parameter| !parameter.bounds.is_empty())
                        .collect::<Vec<_>>();
                    if !parameters.is_empty() {
                        result.insert(symbol, parameters);
                    }
                }
            }
        }
        result
    })
}

/// Instantiate a declaration's requirements with receiver and call-site types.
/// The caller decides trait eligibility using its project/host declaration table.
pub fn builtin_method_requirements(
    object: &Type,
    member: &rils_builtins::BuiltinMember,
    actual_signature: &Type,
    bound_receiver: bool,
) -> Vec<(Type, Type)> {
    let Some(parameters) = member
        .native_symbol
        .and_then(|symbol| contracts().get(symbol))
    else {
        return Vec::new();
    };
    let Some((owner, _, bindings)) = builtin_owner(object) else {
        return Vec::new();
    };
    let declaration = rils_builtins::builtin(owner).expect("builtin owner");
    let generics = declaration
        .type_parameters
        .iter()
        .chain(member.type_parameters)
        .map(|name| (*name, Type::Variable((*name).into())))
        .collect::<HashMap<_, _>>();
    let arguments = declaration
        .type_parameters
        .iter()
        .map(|name| generics[name].clone())
        .collect::<Vec<_>>();
    let self_type = Type::from_builtin_name(owner, &arguments).unwrap_or_else(|| Type::Named {
        name: owner.into(),
        arguments,
    });
    let bindings = bindings
        .into_iter()
        .map(|(name, ty)| (name.into(), ty))
        .collect::<HashMap<String, Type>>();
    let mut inferred = HashMap::new();
    if let Some(signature) = member.signature {
        let mut inputs = signature
            .parameters
            .iter()
            .map(|pattern| resolve_member_pattern(*pattern, &self_type, &generics))
            .collect::<Vec<_>>();
        if !bound_receiver && let Some(receiver) = member.receiver {
            inputs.insert(
                0,
                match receiver {
                    rils_builtins::ReceiverMode::Owned => self_type.clone(),
                    mode => Type::Reference {
                        mutable: mode == rils_builtins::ReceiverMode::Mutable,
                        inner: Box::new(self_type.clone()),
                    },
                },
            );
        }
        let pattern = Type::function(
            inputs,
            resolve_member_pattern(signature.result, &self_type, &generics),
        );
        // Ordinary argument diagnostics report mismatches; known substitutions
        // still let us report violated constraints on incomplete calls.
        let _ = crate::types::infer_generic_arguments(
            &pattern.substitute(&bindings),
            actual_signature,
            &mut inferred,
        );
    }
    parameters
        .iter()
        .flat_map(|parameter| {
            let actual = bindings
                .get(&parameter.name)
                .cloned()
                .unwrap_or_else(|| Type::Variable(parameter.name.clone()))
                .substitute(&inferred);
            parameter
                .bounds
                .iter()
                .map(|bound| {
                    (
                        actual.clone(),
                        bound.substitute(&bindings).substitute(&inferred),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}
