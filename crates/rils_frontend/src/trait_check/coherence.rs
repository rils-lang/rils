use std::collections::{HashMap, HashSet};

use crate::{
    DefId, Type,
    analysis::AnalysisDiagnostic,
    ast::{Program, Stmt},
};

use super::TraitCheckResult;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
enum CoherenceIdentity {
    Definition(DefId),
    LocalPath(String),
    Foreign(String),
}

impl CoherenceIdentity {
    fn is_local(&self) -> bool {
        !matches!(self, Self::Foreign(_))
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) struct CoherenceKey {
    trait_id: CoherenceIdentity,
    trait_arguments: Vec<Type>,
    target_id: CoherenceIdentity,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check_project_coherence(
    trait_name: &str,
    trait_arguments: &[Type],
    target: &Type,
    span: crate::Span,
    trait_ids: &HashMap<String, DefId>,
    types: &HashMap<String, DefId>,
    host_types: &HashSet<String>,
    implementations: &mut HashMap<CoherenceKey, crate::Span>,
    result: &mut TraitCheckResult,
) -> bool {
    let trait_id = trait_ids
        .get(trait_name)
        .copied()
        .map(CoherenceIdentity::Definition)
        .or_else(|| builtin_identity(trait_name, rils_builtins::BuiltinKind::Trait));
    let target_id = match target {
        Type::Named { name, .. } => types
            .get(name)
            .copied()
            .map(CoherenceIdentity::Definition)
            .or_else(|| builtin_type_identity(name))
            .or_else(|| host_type_identity(name, host_types)),
        target => foreign_type_identity(target),
    };
    check_coherence_pair(
        (trait_name, trait_arguments),
        target,
        span,
        trait_id,
        target_id,
        implementations,
        result,
    )
}

fn check_coherence_pair(
    trait_instance: (&str, &[Type]),
    target: &Type,
    span: crate::Span,
    trait_id: Option<CoherenceIdentity>,
    target_id: Option<CoherenceIdentity>,
    implementations: &mut HashMap<CoherenceKey, crate::Span>,
    result: &mut TraitCheckResult,
) -> bool {
    let (trait_name, trait_arguments) = trait_instance;
    let (Some(trait_id), Some(target_id)) = (trait_id, target_id) else {
        return true;
    };
    if matches!(&trait_id, CoherenceIdentity::Foreign(path) if rils_builtins::callable_trait_kind(path).is_some())
    {
        result.diagnostics.push(AnalysisDiagnostic::error(
            format!("callable trait `{trait_name}` is sealed and cannot be implemented manually"),
            span,
        ));
        return false;
    }
    if !trait_id.is_local() && !target_id.is_local() {
        result.diagnostics.push(AnalysisDiagnostic::error(
            "trait impl violates the orphan rule: either the trait or target type must be declared in the current project",
            span,
        ));
        return false;
    }
    let key = CoherenceKey {
        trait_id,
        trait_arguments: trait_arguments.to_vec(),
        target_id,
    };
    if let CoherenceIdentity::Foreign(path) = &key.trait_id {
        let is_builtin = |path: &str, name: &str| {
            rils_builtins::builtin(name).is_some_and(|declaration| declaration.path == path)
        };
        let overlapping =
            rils_builtins::BLANKET_TRAIT_IMPLS
                .iter()
                .find_map(|&(bound, provided)| {
                    let counterpart = if is_builtin(path, bound) {
                        provided
                    } else if is_builtin(path, provided) {
                        bound
                    } else {
                        return None;
                    };
                    implementations.keys().find(|other| {
                        other.target_id == key.target_id
                            && matches!(&other.trait_id, CoherenceIdentity::Foreign(other_path)
                        if is_builtin(other_path, counterpart))
                    })
                });
        if overlapping.is_some() {
            result.diagnostics.push(AnalysisDiagnostic::error(
                format!("trait `{trait_name}` overlaps a standard-library blanket implementation for `{target}`"),
                span,
            ));
            return false;
        }
    }
    let overlaps = implementations.keys().any(|existing| {
        existing.trait_id == key.trait_id
            && existing.target_id == key.target_id
            && existing.trait_arguments.len() == key.trait_arguments.len()
            && existing
                .trait_arguments
                .iter()
                .zip(&key.trait_arguments)
                .all(|(left, right)| crate::types::merge_types(left, right).is_some())
    });
    if overlaps {
        result.diagnostics.push(AnalysisDiagnostic::error(
            format!("trait `{trait_name}` is already implemented for `{target}`"),
            span,
        ));
        return false;
    }
    implementations.insert(key, span);
    true
}

fn builtin_identity(name: &str, kind: rils_builtins::BuiltinKind) -> Option<CoherenceIdentity> {
    if kind == rils_builtins::BuiltinKind::Trait
        && rils_builtins::callable_trait_kind(name).is_some()
    {
        return Some(CoherenceIdentity::Foreign(
            name.rsplit("::").next().unwrap_or(name).to_owned(),
        ));
    }
    rils_builtins::BUILTINS
        .iter()
        .find(|declaration| {
            declaration.kind == kind
                && (declaration.path == name || declaration.path.rsplit("::").next() == Some(name))
        })
        .map(|declaration| CoherenceIdentity::Foreign(declaration.path.to_owned()))
}

fn builtin_type_identity(name: &str) -> Option<CoherenceIdentity> {
    rils_builtins::BUILTINS
        .iter()
        .find(|declaration| {
            matches!(
                declaration.kind,
                rils_builtins::BuiltinKind::Primitive
                    | rils_builtins::BuiltinKind::Struct
                    | rils_builtins::BuiltinKind::Enum
            ) && (declaration.path == name || declaration.path.rsplit("::").next() == Some(name))
        })
        .map(|declaration| CoherenceIdentity::Foreign(declaration.path.to_owned()))
}

fn host_type_identity(name: &str, host_types: &HashSet<String>) -> Option<CoherenceIdentity> {
    host_types
        .iter()
        .find(|candidate| candidate.as_str() == name || candidate.rsplit("::").next() == Some(name))
        .map(|name| CoherenceIdentity::Foreign(name.clone()))
}

fn foreign_type_identity(target: &Type) -> Option<CoherenceIdentity> {
    matches!(
        target,
        Type::String | Type::Integer(_) | Type::Float(_) | Type::Option(_) | Type::Result(_, _)
    )
    .then(|| CoherenceIdentity::Foreign(target_constructor_name(target)))
}

fn target_constructor_name(target: &Type) -> String {
    match target {
        Type::Named { name, .. } => name.clone(),
        Type::String => "string".into(),
        Type::Integer(integer) => integer.name().into(),
        Type::Float(float) => float.name().into(),
        Type::Option(_) => "Option".into(),
        Type::Result(_, _) => "Result".into(),
        other => other.to_string(),
    }
}

pub(super) fn check_local_coherence(
    program: &Program,
    module: &[String],
    resolver: &crate::semantic::DeclarationTypeResolver,
    host_types: &HashSet<String>,
    result: &mut TraitCheckResult,
) {
    #[allow(clippy::too_many_arguments)]
    fn visit(
        statements: &[Stmt],
        module: &[String],
        resolver: &crate::semantic::DeclarationTypeResolver,
        host_types: &HashSet<String>,
        implementations: &mut HashMap<CoherenceKey, crate::Span>,
        invalid_impls: &mut HashSet<crate::Span>,
        result: &mut TraitCheckResult,
    ) {
        for statement in statements {
            match statement {
                Stmt::Module {
                    name,
                    statements: Some(children),
                    ..
                } => {
                    let mut child = module.to_vec();
                    child.push(name.clone());
                    visit(
                        children,
                        &child,
                        resolver,
                        host_types,
                        implementations,
                        invalid_impls,
                        result,
                    );
                }
                Stmt::Impl {
                    trait_name: Some(name),
                    trait_arguments,
                    target,
                    span,
                    ..
                } => {
                    let name = resolver.resolve(&Type::named(name), module).to_string();
                    let target = resolver.resolve(target, module);
                    let required = Type::Named {
                        name: name.clone(),
                        arguments: trait_arguments
                            .iter()
                            .map(|ty| resolver.resolve(ty, module))
                            .collect(),
                    };
                    let arguments = match resolver.trait_instance(&target, &required) {
                        Some(Type::Named { arguments, .. }) => arguments,
                        _ => trait_arguments.clone(),
                    };
                    let local =
                        |name: &str| resolver.is_declared_type(name) && !host_types.contains(name);
                    let trait_id = if local(&name) {
                        Some(CoherenceIdentity::LocalPath(name.clone()))
                    } else {
                        builtin_identity(&name, rils_builtins::BuiltinKind::Trait)
                    };
                    let target_id = match &target {
                        Type::Named { name, .. } if local(name) => {
                            Some(CoherenceIdentity::LocalPath(name.clone()))
                        }
                        Type::Named { name, .. } => builtin_type_identity(name)
                            .or_else(|| host_type_identity(name, host_types)),
                        target => foreign_type_identity(target),
                    };
                    if !check_coherence_pair(
                        (&name, &arguments),
                        &target,
                        *span,
                        trait_id,
                        target_id,
                        implementations,
                        result,
                    ) {
                        invalid_impls.insert(*span);
                    }
                }
                _ => {}
            }
        }
    }
    let mut invalid_impls = HashSet::new();
    visit(
        &program.statements,
        module,
        resolver,
        host_types,
        &mut HashMap::new(),
        &mut invalid_impls,
        result,
    );
    result
        .verified_impls
        .retain(|span| !invalid_impls.contains(span));
}
