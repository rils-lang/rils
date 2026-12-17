//! Resolve callable identities for compiler lowering after type checking.
use super::*;
use crate::semantic::visit::visit_pattern_sites;

pub(crate) fn resolve_program_calls(
    program: &Program,
    source: SourceId,
    definitions: &DefMap,
    host_functions: &HashMap<String, FunctionSignature>,
    results: &mut TypeckResults,
    declarations: (&DeclarationTypeResolver, &[String]),
    host: (
        &crate::HostTypeResolutionResults,
        Option<&rils_host::HostContract>,
    ),
) -> Vec<crate::analysis::AnalysisDiagnostic> {
    resolve_project_calls(
        &[(source, declarations.1, program)],
        definitions,
        host_functions,
        results,
        host,
        declarations.0,
    )
}

pub(crate) fn resolve_project_calls(
    units: &[(SourceId, &[String], &Program)],
    definitions: &DefMap,
    host_functions: &HashMap<String, FunctionSignature>,
    results: &mut TypeckResults,
    host: (
        &crate::HostTypeResolutionResults,
        Option<&rils_host::HostContract>,
    ),
    declarations: &DeclarationTypeResolver,
) -> Vec<crate::analysis::AnalysisDiagnostic> {
    let mut diagnostics = Vec::new();
    results.executable_patterns.clear();
    // A project rebinds every occurrence using all modules' declarations,
    // including fields that were absent or shadowed in a document-only view.
    results.resolved_fields.clear();
    let mut callables = CallableDefinitions {
        declarations: declarations.clone(),
        ..Default::default()
    };
    for (_, module_path, program) in units {
        collect_callable_definitions(
            &program.statements,
            &mut module_path.to_vec(),
            definitions,
            &mut callables,
        );
    }
    for (_, module_path, program) in units {
        collect_callable_aliases(
            &program.statements,
            &mut module_path.to_vec(),
            &mut callables,
        );
        collect_host_aliases(
            &program.statements,
            &mut module_path.to_vec(),
            host_functions,
            &mut callables.host_aliases,
        );
    }
    for (source, module_path, program) in units {
        let expression_ids = ExpressionIdentityMap::allocate(program, *source);
        let pattern_ids = PatternIdentityMap::allocate(program, *source);
        let host_types = crate::HostTypeResolutionView::new(program, *source, host.0);
        visit_pattern_sites(
            &program.statements,
            &mut module_path.to_vec(),
            None,
            &mut |pattern, namespace, self_type| {
                let resolved = results.resolved_pattern(&pattern_ids, pattern);
                match patterns::resolve(declarations, namespace, self_type, host.1, resolved) {
                    Ok(plan) => {
                        results
                            .executable_patterns
                            .insert(pattern_ids.id(pattern), plan.into());
                    }
                    Err(error) => diagnostics.push(error),
                }
            },
        );
        visit_statements(
            &program.statements,
            &mut module_path.to_vec(),
            None,
            &mut |expression, namespace, self_type| {
                let id = expression_ids
                    .get(expression)
                    .expect("visited expression must have a semantic identity");
                if let Expr::Member { object, name, .. } = expression
                    && let Some(ty) = results.expression_type(expression_ids.id(object))
                    && let Some(field) = declarations.resolved_record_field(ty, name)
                {
                    results.resolved_fields.insert(id, field);
                }
                if let Some(definition) = lexical_callee_definition(expression, definitions)
                    .or_else(|| {
                        callables.resolve(
                            expression,
                            &expression_ids,
                            results,
                            namespace,
                            self_type,
                        )
                    })
                {
                    results.resolve_value(id, definition);
                }
                let context = CallResolutionContext {
                    definitions,
                    callables: &callables,
                    host_functions,
                    expression_ids: &expression_ids,
                    results,
                    namespace,
                    self_type,
                    host_types: &host_types,
                };
                let Expr::Call {
                    callee, arguments, ..
                } = expression
                else {
                    // Imported function values use the same canonical path
                    // resolution as direct calls, including imports and shadowing.
                    if matches!(
                        expression,
                        Expr::Variable { .. } | Expr::Path { .. } | Expr::GenericPath { .. }
                    ) && let Some(call) = resolve_callee(expression, &[], None, &context)
                    {
                        let call = match call {
                            ResolvedCall::Import { ref name, .. } => {
                                if let Some(symbol) = rils_builtins::builtin_function(name)
                                    .and_then(|declaration| declaration.native_symbol)
                                {
                                    ResolvedCall::Native {
                                        symbol,
                                        receiver: None,
                                    }
                                } else {
                                    call
                                }
                            }
                            ResolvedCall::Host { .. } => call,
                            _ => return,
                        };
                        results.resolve_call(id, call);
                    }
                    return;
                };
                if !matches!(
                    results.resolved_call(id),
                    Some(ResolvedCall::SumConstructor { .. })
                ) && let Some(call) =
                    resolve_callee(callee, arguments, results.expression_type(id), &context)
                {
                    results.resolve_call(id, call);
                }
            },
        );
    }
    diagnostics
}

struct CallResolutionContext<'a> {
    definitions: &'a DefMap,
    callables: &'a CallableDefinitions,
    host_functions: &'a HashMap<String, FunctionSignature>,
    expression_ids: &'a ExpressionIdentityMap,
    results: &'a TypeckResults,
    namespace: &'a [String],
    self_type: Option<&'a str>,
    host_types: &'a crate::HostTypeResolutionView<'a>,
}

fn resolve_callee(
    callee: &Expr,
    arguments: &[Expr],
    call_result: Option<&Type>,
    context: &CallResolutionContext<'_>,
) -> Option<ResolvedCall> {
    let CallResolutionContext {
        definitions,
        callables,
        host_functions,
        expression_ids,
        results,
        namespace,
        self_type,
        host_types,
    } = context;
    if let Some(definition) = lexical_callee_definition(callee, definitions) {
        return Some(ResolvedCall::Definition(definition));
    }
    if let Some(identity) = function_references::callee_span(callee)
        .and_then(|span| definitions.external_function(span))
    {
        return match identity {
            crate::analysis::ExternalFunction::Builtin(path) => standard_import(path),
            crate::analysis::ExternalFunction::Host(path) => {
                Some(ResolvedCall::Host { path: path.clone() })
            }
        };
    }
    if let Some(definition) = callables
        .resolve(callee, expression_ids, results, namespace, *self_type)
        .or_else(|| {
            callables.resolve_member_call(callee, arguments, call_result, expression_ids, results)
        })
    {
        return Some(ResolvedCall::Definition(definition));
    }
    if let Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } = callee
        && let [.., _, member] = segments.as_slice()
    {
        let owner_arguments = match callee {
            Expr::GenericPath {
                owner_arguments, ..
            } => owner_arguments.clone(),
            _ => Vec::new(),
        };
        let resolved_trait = callables.declarations.resolve(
            &Type::Named {
                name: segments[..segments.len() - 1].join("::"),
                arguments: owner_arguments,
            },
            namespace,
        );
        if callables
            .declarations
            .trait_receiver_mode(&resolved_trait, member)
            .is_some()
        {
            if let Some(receiver) = arguments.first()
                && let Some(receiver_type) = expression_ids
                    .get(receiver)
                    .and_then(|id| results.expression_type(id))
            {
                if let Some(call) = builtin_source_impl_call(
                    receiver_type,
                    Some(&resolved_trait),
                    member,
                    &callables.declarations,
                ) {
                    return Some(call);
                }
                let receiver_type = match (
                    callables
                        .declarations
                        .trait_receiver_mode(&resolved_trait, member),
                    receiver_type,
                ) {
                    (
                        Some(
                            rils_builtins::ReceiverMode::Shared
                            | rils_builtins::ReceiverMode::Mutable,
                        ),
                        Type::Reference { inner, .. },
                    ) => inner.as_ref(),
                    _ => receiver_type,
                };
                if let Some(definition) =
                    callables.trait_method(receiver_type, &resolved_trait, member)
                {
                    return Some(ResolvedCall::Definition(definition));
                }
                if let Type::Named { name, .. } = &resolved_trait
                    && let Some(default) = builtin_source_default_call(
                        name,
                        receiver_type,
                        member,
                        &callables.declarations,
                    )
                {
                    return Some(default);
                }
            }
        } else if let Type::Named {
            name: trait_name, ..
        } = &resolved_trait
            && callables
                .declarations
                .trait_parameters(trait_name)
                .is_some()
            && let Some(result_ty) = call_result
        {
            let target = if matches!(
                crate::standard_library::builtin_trait_name(trait_name),
                Some("TryFrom" | "FromStr")
            ) && let Type::Result(ok, _) = result_ty
            {
                ok.as_ref()
            } else {
                result_ty
            };
            if target.is_type_witness() {
                let arg_types = arguments
                    .iter()
                    .filter_map(|arg| {
                        expression_ids
                            .get(arg)
                            .and_then(|id| results.expression_type(id))
                            .cloned()
                    })
                    .collect::<Vec<_>>();
                if arg_types.len() == arguments.len() {
                    let candidates = callables
                        .declarations
                        .associated_trait_call_candidates(
                            target,
                            member,
                            &arg_types,
                            Some(result_ty),
                        )
                        .into_iter()
                        .filter(|(_, candidate_trait, _)| {
                            matches!(candidate_trait, Type::Named { name, .. } if name == trait_name
                            || crate::standard_library::builtin_trait_name(name).is_some_and(|l| {
                                crate::standard_library::builtin_trait_name(trait_name) == Some(l)
                            }))
                        })
                        .collect::<Vec<_>>();
                    if let [(resolved_target, resolved_trait, _)] = candidates.as_slice() {
                        if let Some(definition) =
                            callables.trait_method(resolved_target, resolved_trait, member)
                        {
                            return Some(ResolvedCall::Definition(definition));
                        }
                        if let Some(call) = builtin_source_impl_call(
                            resolved_target,
                            Some(resolved_trait),
                            member,
                            &callables.declarations,
                        ) {
                            return Some(call);
                        }
                    }
                }
            }
        }
    }
    if let Expr::Member { object, .. } = callee
        && expression_ids
            .get(object)
            .and_then(|id| results.expression_type(id))
            .is_none_or(|ty| matches!(ty, Type::Unknown))
        && let Some(definition) = callables.resolve_untyped_member(callee)
    {
        return Some(ResolvedCall::Definition(definition));
    }
    if let Some(path) = callables.resolve_host(callee, host_functions, namespace, *self_type) {
        return Some(ResolvedCall::Host { path });
    }
    if let Some(definition) = callee_definition(callee, definitions) {
        if let Some(data) = definitions.definition(definition)
            && data.kind == SymbolKind::Function
            && let Some(import) =
                standard_import(&callables.resolve_path(namespace, *self_type, &data.name))
        {
            return Some(import);
        }
        return Some(ResolvedCall::Definition(definition));
    }
    if let Expr::QualifiedPath {
        target,
        trait_name,
        trait_arguments,
        member,
        ..
    } = callee
    {
        let required = callables.declarations.resolve(
            &Type::Named {
                name: trait_name.clone(),
                arguments: trait_arguments.clone(),
            },
            namespace,
        );
        let target = callables.declarations.resolve(target, namespace);
        if let Some(call) =
            builtin_source_impl_call(&target, Some(&required), member, &callables.declarations)
        {
            return Some(call);
        }
        if let Type::Named { name, .. } = required
            && let Some(default) =
                builtin_source_default_call(&name, &target, member, &callables.declarations)
        {
            return Some(default);
        }
    }
    match callee {
        Expr::Member { object, name, .. } => {
            let receiver = results.expression_type(expression_ids.get(object)?)?;
            if let Some(call) =
                builtin_source_impl_call(receiver, None, name, &callables.declarations)
            {
                return Some(call);
            }
            let (resolved_receiver, _) =
                callables.declarations.resolve_member_target(receiver, name);
            let receiver = &resolved_receiver;
            if let Some(call) =
                builtin_source_impl_call(receiver, None, name, &callables.declarations)
            {
                return Some(call);
            }
            let arg_types = arguments
                .iter()
                .filter_map(|arg| {
                    expression_ids
                        .get(arg)
                        .and_then(|id| results.expression_type(id))
                        .cloned()
                })
                .collect::<Vec<_>>();
            if arg_types.len() == arguments.len() {
                let candidates = callables.declarations.member_call_candidates_with_result(
                    receiver,
                    name,
                    &arg_types,
                    call_result,
                );
                if let [(required, _)] = candidates.as_slice()
                    && let Some(call) = builtin_source_impl_call(
                        receiver,
                        Some(required),
                        name,
                        &callables.declarations,
                    )
                {
                    return Some(call);
                }
            }
            let intrinsic = match receiver {
                Type::Integer(_) | Type::IntegerVariable(_) => crate::integer_method(name),
                Type::Float(_) | Type::FloatVariable(_) => crate::float_method(name),
                _ => None,
            };
            if let Some(intrinsic) = intrinsic {
                return Some(ResolvedCall::NumericIntrinsic {
                    symbol: intrinsic.symbol,
                    receiver: Some(rils_builtins::ReceiverMode::Owned),
                });
            }
            let member =
                crate::standard_library::builtin_member_for_type(receiver, name).or_else(|| {
                    (name == "clone")
                        .then(|| rils_builtins::builtin_member("Clone", "clone"))
                        .flatten()
                });
            if let Some(member) =
                member.filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Method)
            {
                if let Some(symbol) = member.native_symbol {
                    return Some(ResolvedCall::Native {
                        symbol,
                        receiver: member.receiver,
                    });
                }
                return None;
            }
            let is_declared = matches!(receiver, Type::Named { name, .. } if callables.declarations.is_declared_type(name));
            let candidates: Vec<_> =
                crate::standard_library::native_trait_method_candidates(name, |owner| {
                    receiver.is_concrete_type()
                        && callables.declarations.implements_trait(receiver, owner)
                })
                .into_iter()
                .filter(|(_, member)| !is_declared || (!member.required && member.native_bridge))
                .collect();
            let defaults =
                crate::standard_library::builtin_trait_default_candidates(name, |owner| {
                    callables.declarations.implements_trait(receiver, owner)
                });
            if let ([(_, member)], []) = (candidates.as_slice(), defaults.as_slice()) {
                return Some(ResolvedCall::Native {
                    symbol: member.native_symbol?,
                    receiver: member.receiver,
                });
            }
            if let ([], [(trait_name, member)]) = (candidates.as_slice(), defaults.as_slice()) {
                return Some(ResolvedCall::TraitDefault {
                    trait_name,
                    method: member.name,
                    receiver: member.receiver?,
                });
            }
            let Type::Named { name: owner, .. } = receiver else {
                return None;
            };
            let path = format!("{owner}::{name}");
            host_functions
                .contains_key(&path)
                .then_some(ResolvedCall::Host { path })
        }
        Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
            let segments = host_types
                .resolved_expression_path(callee)
                .unwrap_or(segments);
            let path = segments.join("::");
            if let Some((member, owner)) =
                segments.split_last().filter(|(_, owner)| !owner.is_empty())
            {
                let owner_arguments = match callee {
                    Expr::GenericPath {
                        owner_arguments, ..
                    } => owner_arguments.clone(),
                    _ => Vec::new(),
                };
                let owner = callables.declarations.associated_owner(
                    &Type::Named {
                        name: owner.join("::"),
                        arguments: owner_arguments,
                    },
                    namespace,
                );
                let mut trait_owner = owner.clone();
                if let Type::Named {
                    name: owner_name,
                    arguments: owner_args,
                } = &mut trait_owner
                    && owner_args.is_empty()
                {
                    if let Some(params) = callables.declarations.type_parameter_names(owner_name) {
                        owner_args.extend(
                            params
                                .into_iter()
                                .map(|p| Type::Variable(format!("#owner:{owner_name}:{p}"))),
                        );
                    } else if let Some(builtin) =
                        crate::standard_library::builtin_named_declaration(owner_name)
                    {
                        owner_args.extend(
                            builtin
                                .type_parameters
                                .iter()
                                .map(|p| Type::Variable(format!("#owner:{owner_name}:{p}"))),
                        );
                    }
                }
                let arg_types = arguments
                    .iter()
                    .filter_map(|arg| {
                        expression_ids
                            .get(arg)
                            .and_then(|id| results.expression_type(id))
                            .cloned()
                    })
                    .collect::<Vec<_>>();
                if !arguments.is_empty() && arg_types.len() == arguments.len() {
                    let candidates = callables.declarations.associated_trait_call_candidates(
                        &trait_owner,
                        member,
                        &arg_types,
                        call_result,
                    );
                    if let [(resolved_target, resolved_trait, _)] = candidates.as_slice() {
                        if let Some(definition) =
                            callables.trait_method(resolved_target, resolved_trait, member)
                        {
                            return Some(ResolvedCall::Definition(definition));
                        }
                        if let Some(call) = builtin_source_impl_call(
                            resolved_target,
                            Some(resolved_trait),
                            member,
                            &callables.declarations,
                        ) {
                            return Some(call);
                        }
                        if matches!(resolved_target, Type::Integer(_)) && member == "try_from" {
                            let symbol = match arg_types.first() {
                                Some(Type::Float(crate::types::FloatType::F32)) => {
                                    "core::integer::try_from_f32"
                                }
                                Some(Type::Float(crate::types::FloatType::F64)) => {
                                    "core::integer::try_from_f64"
                                }
                                _ => "core::integer::try_from",
                            };
                            return Some(ResolvedCall::NumericIntrinsic {
                                symbol,
                                receiver: None,
                            });
                        }
                        if let Type::Named {
                            name: trait_name, ..
                        } = resolved_trait
                            && let Some(builtin_trait) =
                                crate::standard_library::builtin_trait_name(trait_name)
                            && let Some(declaration) =
                                rils_builtins::builtin_member(builtin_trait, member)
                                    .filter(|m| !m.required && m.native_bridge)
                            && let Some(symbol) = declaration.native_symbol
                        {
                            return Some(ResolvedCall::Native {
                                symbol,
                                receiver: declaration.receiver,
                            });
                        }
                    }
                }
                if !matches!(&owner, Type::Named { name, .. } if callables.declarations.is_declared_type(name))
                {
                    let canonical_owner = callables.declarations.resolve_canonical(&owner);
                    if let Some((implementation, method, _)) = callables
                        .declarations
                        .builtin_inherent_impl_match(&canonical_owner, member)
                        && crate::builtin_impls::receiver_mode(method).is_none()
                    {
                        return Some(ResolvedCall::BuiltinImpl {
                            implementation: implementation.id.into(),
                            method: member.into(),
                            receiver: None,
                            target: canonical_owner,
                            trait_type: None,
                        });
                    }
                    if let Some(owner_head) =
                        crate::standard_library::builtin_owner_name(&canonical_owner)
                        && let Some(first_arg) = arg_types.first()
                    {
                        let candidate_targets: &[&Type] = match first_arg {
                            Type::Reference { inner, .. } => &[first_arg, inner.as_ref()],
                            other => &[other],
                        };
                        for candidate in candidate_targets {
                            if let Some((implementation, method, _)) = callables
                                .declarations
                                .builtin_inherent_impl_match(candidate, member)
                                && let Some(receiver_mode) =
                                    crate::builtin_impls::receiver_mode(method)
                                && matches!(
                                    (receiver_mode, first_arg),
                                    (rils_builtins::ReceiverMode::Owned, _)
                                        | (
                                            rils_builtins::ReceiverMode::Shared,
                                            Type::Reference { .. }
                                        )
                                        | (
                                            rils_builtins::ReceiverMode::Mutable,
                                            Type::Reference { mutable: true, .. }
                                        )
                                )
                            {
                                let impl_target = callables
                                    .declarations
                                    .resolve(&implementation.target, &implementation.module);
                                if crate::standard_library::builtin_owner_name(&impl_target)
                                    == Some(owner_head)
                                {
                                    return Some(ResolvedCall::BuiltinImpl {
                                        implementation: implementation.id.into(),
                                        method: member.into(),
                                        receiver: Some(receiver_mode),
                                        target: (*candidate).clone(),
                                        trait_type: None,
                                    });
                                }
                            }
                        }
                    }
                    if let Some(import) = builtin_associated_import(&owner, member) {
                        return Some(import);
                    }
                }
            }
            standard_import(&path).or_else(|| {
                host_functions
                    .contains_key(&path)
                    .then_some(ResolvedCall::Host { path })
            })
        }
        Expr::Variable { name, .. } => native_macro_import(name)
            .or_else(|| standard_import(&callables.resolve_path(namespace, *self_type, name)))
            .or_else(|| standard_import(name))
            .or_else(|| {
                host_functions
                    .contains_key(name)
                    .then(|| ResolvedCall::Host { path: name.clone() })
            }),
        _ => None,
    }
}

fn builtin_source_impl_call(
    target: &Type,
    required: Option<&Type>,
    method: &str,
    declarations: &DeclarationTypeResolver,
) -> Option<ResolvedCall> {
    let (id, receiver, trait_type) =
        declarations.builtin_impl_method_with_trait(target, required, method)?;
    Some(ResolvedCall::BuiltinImpl {
        implementation: id.into(),
        method: method.into(),
        receiver,
        target: target.clone(),
        trait_type,
    })
}

fn builtin_source_default_call(
    trait_name: &str,
    receiver: &Type,
    method: &str,
    declarations: &DeclarationTypeResolver,
) -> Option<ResolvedCall> {
    let trait_name = crate::standard_library::builtin_trait_name(trait_name)?;
    let member = rils_builtins::builtin_member(trait_name, method)?;
    if member.native_symbol.is_some()
        || !declarations.implements_trait(receiver, trait_name)
        || crate::builtin_trait_default(trait_name, method).is_none()
        || crate::standard_library::builtin_trait_member_for_type(receiver, trait_name, method)
            .is_some()
    {
        return None;
    }
    Some(ResolvedCall::TraitDefault {
        trait_name,
        method: member.name,
        receiver: member.receiver?,
    })
}

fn builtin_associated_import(owner: &Type, member_name: &str) -> Option<ResolvedCall> {
    let member =
        crate::standard_library::builtin_member_for_type(owner, member_name).or_else(|| {
            let Type::Named { name, .. } = owner else {
                return None;
            };
            rils_builtins::builtin_member(
                crate::standard_library::builtin_trait_name(name)?,
                member_name,
            )
        })?;
    if member.kind == rils_builtins::BuiltinMemberKind::Constant {
        return None;
    }
    Some(ResolvedCall::Native {
        symbol: member.native_symbol?,
        // A type-qualified method receives its receiver as an explicit argument.
        receiver: None,
    })
}

fn standard_import(path: &str) -> Option<ResolvedCall> {
    let declaration = rils_builtins::builtin_function(path)?;
    let signature = crate::standard_library::standard_function_signature(path)?;
    let capability = match declaration.backend {
        rils_builtins::BuiltinBackend::Host(capability) => capability,
        rils_builtins::BuiltinBackend::Runtime => "core",
        rils_builtins::BuiltinBackend::Intrinsic | rils_builtins::BuiltinBackend::Metadata => {
            return None;
        }
    };
    Some(ResolvedCall::Import {
        name: path.into(),
        signature,
        capability: capability.into(),
    })
}

fn native_macro_import(name: &str) -> Option<ResolvedCall> {
    standard_import(rils_builtins::macro_function(name)?.path)
}

fn collect_callable_definitions(
    statements: &[Stmt],
    namespace: &mut Vec<String>,
    definitions: &DefMap,
    output: &mut CallableDefinitions,
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(statements),
                ..
            } => {
                namespace.push(name.clone());
                collect_callable_definitions(statements, namespace, definitions, output);
                namespace.pop();
            }
            Stmt::Function {
                name, name_span, ..
            } => {
                if let Some(definition) = definitions.resolution(*name_span) {
                    output
                        .functions
                        .insert(qualified_name(namespace, name), definition);
                }
            }
            Stmt::Impl {
                target,
                trait_name,
                trait_arguments,
                methods,
                span,
                ..
            } => {
                let owner = match output.declarations.resolve(target, namespace) {
                    Type::Named { name, .. } => name,
                    other => other.to_string(),
                };
                let required = trait_name.as_ref().map(|trait_name| {
                    match output.declarations.resolve(
                        &Type::Named {
                            name: trait_name.clone(),
                            arguments: trait_arguments.clone(),
                        },
                        namespace,
                    ) {
                        required @ Type::Named { .. } => output
                            .declarations
                            .trait_instance(target, &required)
                            .unwrap_or(required),
                        _ => Type::named(qualified_name(namespace, trait_name)),
                    }
                });
                output.methods.extend(methods.iter().filter_map(|method| {
                    let source = SourceMethodId::new(
                        *span,
                        trait_name.as_deref().unwrap_or_default(),
                        &method.name,
                    );
                    let definition = definitions
                        .method_resolution(&source)
                        .or_else(|| definitions.resolution(method.name_span))?;
                    Some(MethodDefinition {
                        source,
                        owner: owner.clone(),
                        trait_name: required.as_ref().and_then(|ty| match ty {
                            Type::Named { name, .. } => Some(name.clone()),
                            _ => None,
                        }),
                        name: method.name.clone(),
                        definition,
                    })
                }));
            }
            _ => {}
        }
    }
}

fn collect_host_aliases(
    statements: &[Stmt],
    namespace: &mut Vec<String>,
    host_functions: &HashMap<String, FunctionSignature>,
    output: &mut HashMap<String, String>,
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(statements),
                ..
            } => {
                namespace.push(name.clone());
                collect_host_aliases(statements, namespace, host_functions, output);
                namespace.pop();
            }
            Stmt::Use { imports, .. } => {
                for import in imports {
                    let path = import.path.join("::");
                    if import.kind == crate::ast::UseImportKind::Glob {
                        let prefix = format!("{path}::");
                        for candidate in host_functions.keys() {
                            let Some(member) = candidate.strip_prefix(&prefix) else {
                                continue;
                            };
                            if !member.contains("::") {
                                output.insert(qualified_name(namespace, member), candidate.clone());
                            }
                        }
                    } else if host_functions.contains_key(&path)
                        && let Some(binding) = import.binding_name()
                    {
                        output.insert(qualified_name(namespace, binding), path);
                    }
                }
            }
            _ => {}
        }
    }
}

fn collect_callable_aliases(
    statements: &[Stmt],
    namespace: &mut Vec<String>,
    callables: &mut CallableDefinitions,
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(statements),
                ..
            } => {
                namespace.push(name.clone());
                collect_callable_aliases(statements, namespace, callables);
                namespace.pop();
            }
            Stmt::Use { imports, .. } => {
                for import in imports {
                    let path = contextual_name(
                        &callables.declarations.packages,
                        namespace,
                        import.span.source,
                        None,
                        &import.path.join("::"),
                    );
                    if import.kind == crate::ast::UseImportKind::Glob {
                        let prefix = format!("{path}::");
                        let aliases = callables
                            .functions
                            .iter()
                            .filter_map(|(candidate, definition)| {
                                let member = candidate.strip_prefix(&prefix)?;
                                (!member.contains("::")).then_some((member.to_owned(), *definition))
                            })
                            .collect::<Vec<_>>();
                        for (member, definition) in aliases {
                            callables
                                .functions
                                .insert(qualified_name(namespace, &member), definition);
                        }
                        let modules = callables
                            .functions
                            .keys()
                            .filter_map(|candidate| {
                                let remaining = candidate.strip_prefix(&prefix)?;
                                remaining
                                    .split_once("::")
                                    .map(|(module, _)| module.to_owned())
                            })
                            .collect::<HashSet<_>>();
                        for module in modules {
                            callables.path_aliases.insert(
                                qualified_name(namespace, &module),
                                format!("{path}::{module}"),
                            );
                        }
                    } else if let Some(binding) = import.binding_name() {
                        let binding = qualified_name(namespace, binding);
                        if let Some(definition) = callables.functions.get(&path).copied() {
                            callables.functions.insert(binding, definition);
                        } else if rils_builtins::builtin_function(&path).is_some()
                            || callables
                                .functions
                                .keys()
                                .any(|candidate| candidate.starts_with(&format!("{path}::")))
                        {
                            callables.path_aliases.insert(binding, path);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
