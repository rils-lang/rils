//! Parsed default bodies shared by expansion and execution backends.

use std::{collections::HashMap, sync::OnceLock};

use crate::{
    Type,
    ast::{AssociatedType, Stmt, TraitMethod},
};

pub(super) fn builtin_defaults() -> &'static HashMap<String, Vec<TraitMethod>> {
    static DEFAULTS: OnceLock<HashMap<String, Vec<TraitMethod>>> = OnceLock::new();
    DEFAULTS.get_or_init(|| {
        rils_builtins::BUILTINS
            .iter()
            .enumerate()
            .filter_map(|(index, declaration)| {
                if declaration.kind != rils_builtins::BuiltinKind::Trait {
                    return None;
                }
                let source = declaration.source?;
                let source_id = rils_syntax::SourceId::new(
                    rils_syntax::SourceId::GENERATED_BIT
                        | u32::try_from(index + 1).expect("too many built-in declarations"),
                );
                let tokens = rils_syntax::lex_with_source_id(source, source_id)
                    .expect("generated trait source must lex");
                let program = rils_syntax::parser::parse_builtin_declarations(tokens)
                    .expect("generated trait source must parse");
                program.statements.into_iter().find_map(|statement| {
                    if let Stmt::Trait { methods, .. } = statement {
                        Some((declaration.path.to_owned(), methods))
                    } else {
                        None
                    }
                })
            })
            .collect()
    })
}

/// Returns the declaration-owned body, including defaults with a native fast path.
pub fn builtin_trait_default(trait_name: &str, method: &str) -> Option<&'static TraitMethod> {
    let trait_name = crate::standard_library::builtin_trait_name(trait_name)?;
    builtin_defaults()
        .get(trait_name)?
        .iter()
        .find(|candidate| candidate.name == method && candidate.body.is_some())
}

/// An internal function name that preserves trait identity without path separators.
pub fn builtin_default_function_name(trait_name: &str, method: &str) -> String {
    let trait_name = crate::standard_library::builtin_trait_name(trait_name).unwrap_or(trait_name);
    let encoded = trait_name
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("@trait_{encoded}_{method}")
}

/// Instantiates a native receiver's default body without changing method generics.
pub fn specialize_builtin_trait_default(
    trait_instance: &Type,
    target: &Type,
    method: &str,
) -> Option<TraitMethod> {
    let Type::Named { name, arguments } = trait_instance else {
        return None;
    };
    let trait_name = crate::standard_library::builtin_trait_name(name)?;
    let declaration = rils_builtins::builtin(trait_name)?;
    let mut method = builtin_trait_default(trait_name, method)?.clone();
    let resolver = crate::semantic::DeclarationTypeResolver::builtin_default();
    let instance = resolver.trait_instance(target, trait_instance);
    let arguments = match &instance {
        Some(Type::Named { arguments, .. }) => arguments,
        _ => arguments,
    };
    let mut bindings = declaration
        .type_parameters
        .iter()
        .map(|name| (*name).to_owned())
        .zip(arguments.iter().cloned())
        .collect::<HashMap<_, _>>();
    bindings.insert("Self".into(), target.clone());
    let associated_types = declaration
        .members
        .iter()
        .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::AssociatedType)
        .map(|member| AssociatedType {
            name: member.name.into(),
            name_span: method.span,
            generic_parameters: Vec::new(),
            value: crate::standard_library::builtin_associated_type(
                target,
                trait_name,
                member.name,
            ),
            span: method.span,
        })
        .collect::<Vec<_>>();
    let resolve = |ty: Type| {
        resolver.resolve_canonical(
            &super::resolve_associated_type(ty, target, trait_name, &associated_types)
                .substitute(&bindings),
        )
    };
    for parameter in &mut method.parameters {
        parameter.type_annotation = parameter.type_annotation.take().map(resolve);
    }
    method.return_type = method.return_type.take().map(resolve);
    for parameter in &mut method.generic_parameters {
        parameter.bounds = std::mem::take(&mut parameter.bounds)
            .into_iter()
            .map(resolve)
            .collect();
        parameter.default = parameter.default.take().map(resolve);
    }
    if let Some(body) = &mut method.body {
        super::resolve_block_types(body, target, trait_name, &associated_types);
        super::substitution::block(body, &bindings);
    }
    Some(method)
}
