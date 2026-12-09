//! Exports source defaults as ordinary generic functions for bytecode lowering.

use super::*;
use crate::ast::{GenericParameter, Visibility};

/// Adds callable copies of declaration-owned defaults without native entry points.
pub fn append_bytecode_trait_defaults(program: &mut Program, owner_source: rils_syntax::SourceId) {
    for declaration in rils_builtins::BUILTINS {
        if declaration.kind != rils_builtins::BuiltinKind::Trait
            || !declaration.members.iter().any(|member| {
                !member.required
                    && member.native_symbol.is_none()
                    && builtin_trait_default(declaration.path, member.name).is_some()
            })
        {
            continue;
        }
        let trait_name = declaration.path;
        let Some(methods) =
            builtin_methods_for_impl(trait_name, owner_source, &mut program.generated_sources)
        else {
            continue;
        };
        let trait_arguments = declaration
            .type_parameters
            .iter()
            .map(|name| Type::Variable((*name).into()))
            .collect::<Vec<_>>();
        let target = Type::BoundVariable {
            name: "@TraitSelf".into(),
            bounds: vec![Type::Named {
                name: trait_name.into(),
                arguments: trait_arguments.clone(),
            }],
        };
        let associated_types = declaration
            .members
            .iter()
            .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::AssociatedType)
            .map(|member| AssociatedType {
                name: member.name.into(),
                name_span: rils_syntax::Span::default(),
                generic_parameters: Vec::new(),
                value: Some(Type::Associated {
                    base: Box::new(target.clone()),
                    trait_name: Some(trait_name.into()),
                    trait_arguments: trait_arguments.clone(),
                    name: member.name.into(),
                    arguments: Vec::new(),
                }),
                span: rils_syntax::Span::default(),
            })
            .collect::<Vec<_>>();
        for method in methods {
            if declaration
                .member(&method.name)
                .is_none_or(|member| member.native_symbol.is_some())
            {
                continue;
            }
            let Some(mut body) = method.body else {
                continue;
            };
            resolve_block_types(&mut body, &target, trait_name, &associated_types);
            substitution::block(
                &mut body,
                &HashMap::from([(String::from("Self"), target.clone())]),
            );
            let mut generics = vec![GenericParameter {
                is_const: false,
                name: "@TraitSelf".into(),
                // Selection already checked the concrete trait implementation.
                bounds: Vec::new(),
                default: None,
                span: method.span,
            }];
            generics.extend(
                declaration
                    .type_parameters
                    .iter()
                    .map(|name| GenericParameter {
                        is_const: false,
                        name: (*name).into(),
                        bounds: Vec::new(),
                        default: None,
                        span: method.span,
                    }),
            );
            generics.extend(method.generic_parameters.into_iter().map(|mut parameter| {
                parameter.bounds = parameter
                    .bounds
                    .into_iter()
                    .map(|ty| resolve_associated_type(ty, &target, trait_name, &associated_types))
                    .collect();
                parameter
            }));
            let parameters = method
                .parameters
                .into_iter()
                .map(|mut parameter| {
                    parameter.type_annotation = parameter.type_annotation.map(|ty| {
                        resolve_associated_type(ty, &target, trait_name, &associated_types)
                    });
                    if parameter.name == "self" && parameter.type_annotation.is_none() {
                        parameter.type_annotation = Some(target.clone());
                    }
                    parameter
                })
                .collect();
            program.statements.push(Stmt::Function {
                visibility: Visibility::Private,
                attributes: Vec::new(),
                name: builtin_default_function_name(trait_name, &method.name),
                name_span: method.name_span,
                generic_parameters: generics,
                parameters,
                return_type: method
                    .return_type
                    .map(|ty| resolve_associated_type(ty, &target, trait_name, &associated_types)),
                body,
                span: method.span,
            });
        }
    }
}
