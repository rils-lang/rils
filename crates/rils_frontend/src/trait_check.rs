use std::collections::{HashMap, HashSet};

use crate::{
    DefId,
    analysis::AnalysisDiagnostic,
    ast::{AssociatedType, GenericParameter, ImplMethod, Program, Stmt, TraitMethod},
    types::Type,
};

mod coherence;
mod contracts;
mod orphan;
pub(crate) mod overlap;

use contracts::{check_builtin_associated_types, check_builtin_methods, check_contract};
mod iterator_contract;

use coherence::{CoherenceKey, check_local_coherence, check_project_coherence};

#[derive(Clone)]
struct TraitRequirement {
    name: String,
    module: Vec<String>,
    generic_parameters: Vec<GenericParameter>,
    bounds: Vec<Type>,
    associated_types: Vec<AssociatedType>,
    methods: Vec<TraitMethod>,
}

struct ProjectDeclarations<'a> {
    resolver: &'a crate::semantic::DeclarationTypeResolver,
    traits: &'a HashMap<String, TraitRequirement>,
    trait_ids: &'a HashMap<String, DefId>,
    types: &'a HashMap<String, DefId>,
    host_types: &'a HashSet<String>,
}

pub(crate) struct TraitCheckResult {
    pub(crate) diagnostics: Vec<AnalysisDiagnostic>,
    pub(crate) coherence_diagnostics: Vec<AnalysisDiagnostic>,
    pub(crate) verified_impls: Vec<crate::Span>,
}

impl TraitCheckResult {
    fn coherence_error(&mut self, diagnostic: AnalysisDiagnostic) {
        self.coherence_diagnostics.push(diagnostic.clone());
        self.diagnostics.push(diagnostic);
    }
}

#[cfg(test)]
pub(crate) fn analyze(program: &Program) -> TraitCheckResult {
    analyze_with_host_types(program, &HashSet::new())
}

#[cfg(test)]
fn analyze_with_host_types(program: &Program, host_types: &HashSet<String>) -> TraitCheckResult {
    let resolver = crate::semantic::DeclarationTypeResolver::from_programs([(&[][..], program)]);
    analyze_with_declarations(program, host_types, &resolver, &[])
}

pub(crate) fn analyze_with_declarations(
    program: &Program,
    host_types: &HashSet<String>,
    resolver: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
) -> TraitCheckResult {
    let mut traits = HashMap::new();
    collect(&program.statements, &mut module.to_vec(), &mut traits);

    let mut result = TraitCheckResult {
        diagnostics: Vec::new(),
        coherence_diagnostics: Vec::new(),
        verified_impls: Vec::new(),
    };
    let invalid_impls = check_local_coherence(program, module, resolver, host_types, &mut result);
    check_impls(
        &program.statements,
        module,
        resolver,
        &traits,
        &invalid_impls,
        &mut result,
    );
    iterator_contract::check(&[(module, program)], resolver, &mut result.diagnostics);
    orphan::check_inherent_targets(program, module, resolver, host_types, &mut result);
    result
}

#[cfg(test)]
pub(crate) fn analyze_project(
    programs: &[(&[String], &Program)],
    definitions: &crate::semantic::DefMap,
    host_types: &HashSet<String>,
) -> TraitCheckResult {
    let resolver =
        crate::semantic::DeclarationTypeResolver::from_programs(programs.iter().copied());
    analyze_project_with_resolver(programs, definitions, host_types, &resolver)
}

pub(crate) fn analyze_project_with_resolver(
    programs: &[(&[String], &Program)],
    definitions: &crate::semantic::DefMap,
    host_types: &HashSet<String>,
    resolver: &crate::semantic::DeclarationTypeResolver,
) -> TraitCheckResult {
    let mut traits = HashMap::new();
    let mut trait_ids = HashMap::new();
    let mut types = HashMap::new();
    for (module_path, program) in programs {
        collect_project_declarations(
            &program.statements,
            &mut module_path.to_vec(),
            definitions,
            &mut traits,
            &mut trait_ids,
            &mut types,
        );
    }

    let mut result = TraitCheckResult {
        diagnostics: Vec::new(),
        coherence_diagnostics: Vec::new(),
        verified_impls: Vec::new(),
    };
    let declarations = ProjectDeclarations {
        resolver,
        traits: &traits,
        trait_ids: &trait_ids,
        types: &types,
        host_types,
    };
    let mut implementations = HashMap::new();
    for (module_path, program) in programs {
        check_project_impls(
            &program.statements,
            module_path,
            &declarations,
            &mut implementations,
            &mut result,
        );
        orphan::check_inherent_targets(
            program,
            module_path,
            declarations.resolver,
            host_types,
            &mut result,
        );
    }
    iterator_contract::check(programs, declarations.resolver, &mut result.diagnostics);
    result
}

fn collect_project_declarations(
    statements: &[Stmt],
    module_path: &mut Vec<String>,
    definitions: &crate::semantic::DefMap,
    traits: &mut HashMap<String, TraitRequirement>,
    trait_ids: &mut HashMap<String, DefId>,
    types: &mut HashMap<String, DefId>,
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(children),
                ..
            } => {
                module_path.push(name.clone());
                collect_project_declarations(
                    children,
                    module_path,
                    definitions,
                    traits,
                    trait_ids,
                    types,
                );
                module_path.pop();
            }
            Stmt::Trait {
                name,
                name_span,
                generic_parameters,
                bounds,
                associated_types,
                methods,
                ..
            } => {
                let path = qualified(module_path, name);
                traits.insert(
                    path.clone(),
                    TraitRequirement {
                        name: path.clone(),
                        module: module_path.clone(),
                        generic_parameters: generic_parameters.clone(),
                        bounds: bounds.clone(),
                        associated_types: associated_types.clone(),
                        methods: methods.clone(),
                    },
                );
                if let Some(definition) = definitions.definition_at(*name_span) {
                    trait_ids.insert(path, definition.id);
                }
            }
            Stmt::Struct {
                name, name_span, ..
            }
            | Stmt::Enum {
                name, name_span, ..
            } => {
                if let Some(definition) = definitions.definition_at(*name_span) {
                    types.insert(qualified(module_path, name), definition.id);
                }
            }
            _ => {}
        }
    }
}

fn check_project_impls(
    statements: &[Stmt],
    module_path: &[String],
    declarations: &ProjectDeclarations<'_>,
    implementations: &mut HashMap<CoherenceKey, crate::Span>,
    result: &mut TraitCheckResult,
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(children),
                ..
            } => {
                let mut child_path = module_path.to_vec();
                child_path.push(name.clone());
                check_project_impls(children, &child_path, declarations, implementations, result);
            }
            Stmt::Impl {
                generic_parameters,
                trait_name: Some(trait_name),
                trait_arguments,
                target,
                associated_types,
                methods,
                span,
                ..
            } => {
                let trait_name = declarations
                    .resolver
                    .resolve(&Type::named(trait_name), module_path)
                    .to_string();
                if !declarations.resolver.is_declared_type(&trait_name)
                    && crate::standard_library::builtin_trait_name(&trait_name) == Some("BitFlags")
                {
                    result.diagnostics.push(AnalysisDiagnostic::error(
                        "BitFlags is reserved for host enums marked as flags",
                        *span,
                    ));
                    continue;
                }
                let supported =
                    check_impl_generic_bounds(generic_parameters, &mut result.diagnostics);
                let target = declarations.resolver.resolve(target, module_path);
                let required = Type::Named {
                    name: trait_name.clone(),
                    arguments: trait_arguments
                        .iter()
                        .map(|ty| declarations.resolver.resolve(ty, module_path))
                        .collect(),
                };
                let arguments = match declarations.resolver.trait_instance(&target, &required) {
                    Some(Type::Named { arguments, .. }) => arguments,
                    _ => trait_arguments.clone(),
                };
                let coherent = check_project_coherence(
                    &trait_name,
                    &arguments,
                    &target,
                    *span,
                    declarations.trait_ids,
                    declarations.types,
                    declarations.host_types,
                    implementations,
                    result,
                    declarations.resolver,
                );
                let Some(requirement) = declarations.traits.get(&trait_name) else {
                    check_builtin_supertraits(
                        declarations.resolver,
                        module_path,
                        &required,
                        &target,
                        generic_parameters,
                        *span,
                        &mut result.diagnostics,
                    );
                    check_builtin_associated_types(
                        &trait_name,
                        associated_types,
                        *span,
                        &mut result.diagnostics,
                    );
                    if coherent {
                        check_builtin_methods(
                            declarations.resolver,
                            module_path,
                            &trait_name,
                            &target,
                            trait_arguments,
                            associated_types,
                            methods,
                            *span,
                            &mut result.diagnostics,
                        );
                    }
                    continue;
                };
                let contract_valid = check_contract(
                    declarations.resolver,
                    module_path,
                    requirement,
                    &target,
                    trait_arguments,
                    associated_types,
                    methods,
                    generic_parameters,
                    *span,
                    &mut result.diagnostics,
                );
                if supported && contract_valid && coherent {
                    result.verified_impls.push(*span);
                }
            }
            _ => {}
        }
    }
}

fn collect(
    statements: &[Stmt],
    path: &mut Vec<String>,
    traits: &mut HashMap<String, TraitRequirement>,
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(module_statements),
                ..
            } => {
                path.push(name.clone());
                collect(module_statements, path, traits);
                path.pop();
            }
            Stmt::Trait {
                name,
                generic_parameters,
                bounds,
                associated_types,
                methods,
                ..
            } => {
                let requirement = TraitRequirement {
                    name: qualified(path, name),
                    module: path.clone(),
                    generic_parameters: generic_parameters.clone(),
                    bounds: bounds.clone(),
                    associated_types: associated_types.clone(),
                    methods: methods.clone(),
                };
                traits.insert(qualified(path, name), requirement);
            }
            _ => {}
        }
    }
}

fn check_impls(
    statements: &[Stmt],
    module: &[String],
    resolver: &crate::semantic::DeclarationTypeResolver,
    traits: &HashMap<String, TraitRequirement>,
    invalid_impls: &HashSet<crate::Span>,
    result: &mut TraitCheckResult,
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(module_statements),
                ..
            } => {
                let mut child = module.to_vec();
                child.push(name.clone());
                check_impls(
                    module_statements,
                    &child,
                    resolver,
                    traits,
                    invalid_impls,
                    result,
                );
            }
            Stmt::Impl {
                generic_parameters,
                trait_name: Some(trait_name),
                trait_arguments,
                target,
                associated_types,
                methods,
                span,
                ..
            } => {
                let trait_name = resolver
                    .resolve(&Type::named(trait_name), module)
                    .to_string();
                if !resolver.is_declared_type(&trait_name)
                    && crate::standard_library::builtin_trait_name(&trait_name) == Some("BitFlags")
                {
                    result.diagnostics.push(AnalysisDiagnostic::error(
                        "BitFlags is reserved for host enums marked as flags",
                        *span,
                    ));
                    continue;
                }
                let supported =
                    check_impl_generic_bounds(generic_parameters, &mut result.diagnostics);
                let Some(requirement) = traits.get(&trait_name) else {
                    if !resolver.is_declared_type(&trait_name) {
                        check_builtin_supertraits(
                            resolver,
                            module,
                            &Type::Named {
                                name: trait_name.clone(),
                                arguments: trait_arguments.clone(),
                            },
                            target,
                            generic_parameters,
                            *span,
                            &mut result.diagnostics,
                        );
                        check_builtin_associated_types(
                            &trait_name,
                            associated_types,
                            *span,
                            &mut result.diagnostics,
                        );
                        if !invalid_impls.contains(span) {
                            check_builtin_methods(
                                resolver,
                                module,
                                &trait_name,
                                target,
                                trait_arguments,
                                associated_types,
                                methods,
                                *span,
                                &mut result.diagnostics,
                            );
                        }
                    }
                    continue;
                };
                let contract_valid = check_contract(
                    resolver,
                    module,
                    requirement,
                    target,
                    trait_arguments,
                    associated_types,
                    methods,
                    generic_parameters,
                    *span,
                    &mut result.diagnostics,
                );
                if supported && contract_valid && !invalid_impls.contains(span) {
                    result.verified_impls.push(*span);
                }
            }
            _ => {}
        }
    }
}

fn check_builtin_supertraits(
    resolver: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
    required: &Type,
    target: &Type,
    parameters: &[GenericParameter],
    span: crate::Span,
    diagnostics: &mut Vec<AnalysisDiagnostic>,
) {
    let assumptions = parameters
        .iter()
        .map(|parameter| {
            (
                parameter.name.clone(),
                Type::BoundVariable {
                    name: parameter.name.clone(),
                    bounds: parameter
                        .bounds
                        .iter()
                        .map(|bound| resolver.resolve(bound, module))
                        .collect(),
                },
            )
        })
        .collect();
    let target = resolver.resolve(target, module).substitute(&assumptions);
    let required = resolver.resolve(required, module).substitute(&assumptions);
    for bound in resolver.trait_supertraits(&target, &required) {
        if resolver.trait_obligation(&target, &bound) != crate::semantic::TraitObligation::Satisfied
        {
            diagnostics.push(AnalysisDiagnostic::error(
                format!("type `{target}` must implement supertrait `{bound}` before implementing `{required}`"),
                span,
            ));
        }
    }
}

fn check_impl_generic_bounds(
    generic_parameters: &[GenericParameter],
    diagnostics: &mut Vec<AnalysisDiagnostic>,
) -> bool {
    let diagnostics_start = diagnostics.len();
    let mut names = HashSet::new();
    for parameter in generic_parameters {
        if !names.insert(&parameter.name) {
            diagnostics.push(AnalysisDiagnostic::error(
                format!("duplicate generic parameter `{}`", parameter.name),
                parameter.span,
            ));
        }
    }
    diagnostics.len() == diagnostics_start
}

fn qualified(path: &[String], name: &str) -> String {
    crate::semantic::source_type_path(path, name)
}

#[cfg(test)]
#[path = "../tests/unit/trait_check.rs"]
mod tests;
