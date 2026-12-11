//! Exports source defaults as ordinary generic functions for bytecode lowering.

use std::{collections::HashSet, sync::OnceLock};

use super::*;
use crate::ast::{GenericParameter, Visibility};

struct CachedTraitDefault {
    function_name: String,
    method_name: String,
    referenced_names: HashSet<String>,
    stmt: Stmt,
    source: rils_syntax::SourceFile,
}

fn build_bytecode_trait_defaults(
    owner_source: rils_syntax::SourceId,
    generated_sources: &mut Vec<rils_syntax::SourceFile>,
) -> Vec<CachedTraitDefault> {
    let mut entries = Vec::new();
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
        let Some(methods) = builtin_methods_for_impl(trait_name, owner_source, generated_sources)
        else {
            continue;
        };
        let source_file = generated_sources
            .last()
            .expect("generated source pushed")
            .clone();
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
            let mut referenced_names = HashSet::new();
            crate::builtin_impls::collect_ast_names(&body.statements, &mut referenced_names);
            let function_name = builtin_default_function_name(trait_name, &method.name);
            let stmt = Stmt::Function {
                visibility: Visibility::Private,
                attributes: Vec::new(),
                name: function_name.clone(),
                name_span: method.name_span,
                generic_parameters: generics,
                parameters,
                return_type: method
                    .return_type
                    .map(|ty| resolve_associated_type(ty, &target, trait_name, &associated_types)),
                body,
                span: method.span,
            };
            entries.push(CachedTraitDefault {
                function_name,
                method_name: method.name,
                referenced_names,
                stmt,
                source: source_file.clone(),
            });
        }
    }
    entries
}

fn cached_unknown_trait_defaults() -> &'static [CachedTraitDefault] {
    static CACHED: OnceLock<Vec<CachedTraitDefault>> = OnceLock::new();
    CACHED.get_or_init(|| {
        // Reserve a disjoint generated-source namespace (0x4200) so cached trait-default
        // spans can never collide with per-impl expansions in `SourceId::UNKNOWN` (0).
        let mut sources = Vec::new();
        build_bytecode_trait_defaults(rils_syntax::SourceId::new(0x4200), &mut sources)
    })
}

pub(crate) fn cached_trait_default_deps() -> &'static [(String, HashSet<String>)] {
    static DEPS: OnceLock<Vec<(String, HashSet<String>)>> = OnceLock::new();
    DEPS.get_or_init(|| {
        cached_unknown_trait_defaults()
            .iter()
            .map(|entry| (entry.method_name.clone(), entry.referenced_names.clone()))
            .collect()
    })
}

fn append_filtered(
    program: &mut Program,
    entries: &[CachedTraitDefault],
    reachable: Option<&HashSet<String>>,
) {
    let existing: HashSet<String> = program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::Function { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    let mut existing_sources: HashSet<rils_syntax::SourceId> = program
        .generated_sources
        .iter()
        .map(|file| file.id)
        .collect();
    for entry in entries {
        if let Some(names) = reachable
            && !names.contains(&entry.method_name)
        {
            continue;
        }
        if !existing.contains(&entry.function_name) {
            program.statements.push(entry.stmt.clone());
            if existing_sources.insert(entry.source.id) {
                program.generated_sources.push(entry.source.clone());
            }
        }
    }
}

/// Adds callable copies of declaration-owned defaults without native entry points.
pub fn append_bytecode_trait_defaults(program: &mut Program, owner_source: rils_syntax::SourceId) {
    if owner_source == rils_syntax::SourceId::UNKNOWN {
        append_filtered(program, cached_unknown_trait_defaults(), None);
        return;
    }
    let mut sources = program.generated_sources.clone();
    let entries = build_bytecode_trait_defaults(owner_source, &mut sources);
    append_filtered(program, &entries, None);
}

/// Adds only declaration-owned trait default bodies reachable from `program` (and `extra_programs`).
pub fn append_reachable_bytecode_trait_defaults(
    program: &mut Program,
    extra_programs: &[&Program],
    owner_source: rils_syntax::SourceId,
) {
    let mut all_programs = Vec::with_capacity(1 + extra_programs.len());
    all_programs.push(&*program);
    all_programs.extend_from_slice(extra_programs);
    let reachable = crate::builtin_impls::transitive_reachable_names(&all_programs);
    if owner_source == rils_syntax::SourceId::UNKNOWN {
        append_filtered(program, cached_unknown_trait_defaults(), Some(&reachable));
        return;
    }
    let mut sources = program.generated_sources.clone();
    let entries = build_bytecode_trait_defaults(owner_source, &mut sources);
    append_filtered(program, &entries, Some(&reachable));
}
