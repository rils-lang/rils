//! Symbol discovery performed before expression lowering.

use std::collections::{HashMap, HashSet};

use crate::{
    ast::{Block, Parameter, Stmt},
    bytecode::CompileError,
    source::Span,
    types::Type,
};

use super::{
    FunctionId, HirIteratorMethods, HirTraitImplementation, HirTypeDefinition, TypeId, TypeSymbols,
};
#[derive(Clone)]
pub(super) struct FunctionDeclaration<'a> {
    pub(super) generic_parameters: Vec<crate::ast::GenericParameter>,
    pub(super) owner_parameter_count: usize,
    pub(super) name: &'a str,
    pub(super) name_span: Span,
    pub(super) qualified_name: String,
    pub(super) parameters: &'a [Parameter],
    pub(super) return_type: Option<&'a Type>,
    pub(super) body: &'a Block,
    pub(super) span: Span,
    pub(super) exported: bool,
    pub(super) self_type: Option<Type>,
    pub(super) trait_type: Option<Type>,
    pub(super) source_method: Option<rils_frontend::semantic::SourceMethodId>,
}

#[derive(Clone, Copy)]
pub(super) struct MethodInfo {
    pub(super) function: FunctionId,
    pub(super) receiver: Option<ReceiverMode>,
    pub(super) source: crate::source::SourceId,
}

/// Canonical declaration identities for calls synthesized during lowering.
pub(super) type TraitCallables = HashMap<rils_frontend::semantic::SourceMethodId, MethodInfo>;

pub(super) fn collect_trait_callables(
    statements: &[Stmt],
    module: &[String],
    resolver: &rils_frontend::semantic::DeclarationTypeResolver,
    callables: &HashMap<String, MethodInfo>,
    result: &mut TraitCallables,
) {
    for statement in statements {
        match statement {
            Stmt::Impl {
                target,
                trait_name: Some(trait_name),
                trait_arguments,
                methods,
                span,
                ..
            } => {
                let method_target = resolver.resolve(target, module).to_string();
                let method_trait =
                    normalized_trait_name(resolver, target, module, trait_name, trait_arguments);
                for method in methods {
                    if let Some(callable) = callables.get(&method_key(
                        &method_target,
                        Some(&method_trait),
                        &method.name,
                    )) {
                        result.insert(
                            rils_frontend::semantic::SourceMethodId::new(
                                *span,
                                trait_name,
                                &method.name,
                            ),
                            *callable,
                        );
                    }
                }
            }
            Stmt::Module {
                name,
                statements: Some(children),
                ..
            } => {
                let mut module = module.to_vec();
                module.push(name.clone());
                collect_trait_callables(children, &module, resolver, callables, result);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ReceiverMode {
    Owned,
    Reference { mutable: bool },
}

pub(super) fn function_declaration(statement: &Stmt) -> Option<FunctionDeclaration<'_>> {
    let exported = statement
        .visibility()
        .is_some_and(|visibility| visibility.is_public());
    let Stmt::Function {
        name,
        name_span,
        parameters,
        generic_parameters,
        return_type,
        body,
        span,
        ..
    } = statement
    else {
        return None;
    };
    let owner_parameter_count = if name.starts_with("@trait_") {
        rils_builtins::BUILTINS
            .iter()
            .filter(|decl| decl.kind == rils_builtins::BuiltinKind::Trait)
            .find_map(|decl| {
                decl.members
                    .iter()
                    .any(|member| {
                        rils_frontend::builtin_default_function_name(decl.path, member.name)
                            == *name
                    })
                    .then_some(1 + decl.type_parameters.len())
            })
            .unwrap_or(0)
    } else if name.starts_with("@impl_") {
        rils_frontend::builtin_impls()
            .iter()
            .find_map(|implementation| {
                implementation
                    .methods
                    .iter()
                    .any(|method| {
                        rils_frontend::builtin_impl_function_name(implementation.id, &method.name)
                            == *name
                    })
                    .then_some(implementation.generic_parameters.len())
            })
            .unwrap_or(0)
    } else {
        0
    };
    Some(FunctionDeclaration {
        owner_parameter_count,
        generic_parameters: generic_parameters.clone(),
        name,
        name_span: *name_span,
        qualified_name: name.clone(),
        parameters,
        return_type: return_type.as_ref(),
        body,
        span: *span,
        exported,
        self_type: None,
        trait_type: None,
        source_method: None,
    })
}

pub(super) fn collect_nested_symbols(
    statements: &[Stmt],
    prefix: &mut Vec<String>,
    functions: &mut HashMap<String, FunctionId>,
    types: &mut TypeSymbols,
    type_definitions: &mut Vec<HirTypeDefinition>,
) -> Result<(), CompileError> {
    for statement in statements {
        let Stmt::Module {
            name,
            statements: Some(module_statements),
            ..
        } = statement
        else {
            continue;
        };
        prefix.push(name.clone());
        for statement in module_statements {
            match statement {
                Stmt::Function { name, span, .. } => {
                    let qualified = qualified_name(prefix, name);
                    let next_id = functions.values().copied().max().unwrap_or(0) + 1;
                    if functions.insert(qualified.clone(), next_id).is_some() {
                        return Err(CompileError::unsupported(
                            format!("duplicate function `{qualified}`"),
                            *span,
                        ));
                    }
                    functions.entry(name.clone()).or_insert(next_id);
                }
                Stmt::Struct {
                    name,
                    name_span,
                    attributes,
                    generic_parameters,
                    fields,
                    ..
                } => {
                    let qualified = qualified_name(prefix, name);
                    let id = type_definitions.len();
                    types.names.insert(qualified.clone(), id);
                    types.names.entry(name.clone()).or_insert(id);
                    types.declarations.insert(*name_span, id);
                    type_definitions.push(HirTypeDefinition::Struct {
                        name: qualified,
                        opaque_native: rils_frontend::ast::has_compiler_internal_attribute(
                            attributes,
                        ),
                        generic_parameters: generic_parameters.clone(),
                        fields: fields.iter().map(|field| field.field.clone()).collect(),
                    });
                }
                Stmt::Enum {
                    name,
                    name_span,
                    generic_parameters,
                    variants,
                    ..
                } => {
                    let qualified = qualified_name(prefix, name);
                    let id = type_definitions.len();
                    types.names.insert(qualified.clone(), id);
                    types.names.entry(name.clone()).or_insert(id);
                    types.declarations.insert(*name_span, id);
                    type_definitions.push(HirTypeDefinition::Enum {
                        name: qualified,
                        generic_parameters: generic_parameters.clone(),
                        variants: variants.clone(),
                    });
                }
                _ => {}
            }
        }
        collect_nested_symbols(
            module_statements,
            prefix,
            functions,
            types,
            type_definitions,
        )?;
        prefix.pop();
    }
    Ok(())
}

pub(super) fn collect_nested_function_declarations<'a>(
    statements: &'a [Stmt],
    prefix: &mut Vec<String>,
    functions: &HashMap<String, FunctionId>,
    declarations: &mut Vec<(FunctionId, FunctionDeclaration<'a>)>,
) {
    for statement in statements {
        let Stmt::Module {
            name,
            statements: Some(module_statements),
            ..
        } = statement
        else {
            continue;
        };
        prefix.push(name.clone());
        for statement in module_statements {
            if let Some(mut declaration) = function_declaration(statement) {
                declaration.qualified_name = qualified_name(prefix, declaration.name);
                declarations.push((functions[&declaration.qualified_name], declaration));
            }
        }
        collect_nested_function_declarations(module_statements, prefix, functions, declarations);
        prefix.pop();
    }
}

pub(super) fn collect_use_aliases(
    statements: &[Stmt],
    prefix: &mut Vec<String>,
    declarations: &rils_frontend::semantic::DeclarationTypeResolver,
    functions: &mut HashMap<String, FunctionId>,
    types: &mut HashMap<String, TypeId>,
    public_symbols: &HashSet<String>,
    resolved: &rils_frontend::analysis::ModuleImports,
) {
    for statement in statements {
        match statement {
            Stmt::Use { imports, .. } => {
                for import in imports {
                    let pkg_root = declarations.package_root_for(prefix, import.span.source);
                    let candidates = use_resolution_candidates(prefix, &pkg_root, &import.path);
                    for export in resolved.get(&import.span).into_iter().flatten() {
                        if export.kind == rils_frontend::analysis::SymbolKind::Type
                            && let Some(id) = types.get(&export.canonical_path).copied()
                        {
                            types.insert(qualified_name(prefix, &export.name), id);
                        }
                        if export.kind == rils_frontend::analysis::SymbolKind::Function
                            && let Some(id) = functions.get(&export.canonical_path).copied()
                        {
                            functions.insert(qualified_name(prefix, &export.name), id);
                        }
                    }
                    if import.kind == crate::ast::UseImportKind::Glob {
                        let type_members = types
                            .iter()
                            .filter_map(|(name, id)| {
                                if !public_symbols.contains(name) {
                                    return None;
                                }
                                let member = candidates
                                    .iter()
                                    .find_map(|candidate| immediate_path_member(name, candidate))?;
                                Some((member.to_owned(), *id))
                            })
                            .collect::<Vec<_>>();
                        for (name, id) in type_members {
                            types.insert(qualified_name(prefix, &name), id);
                        }
                        let public_modules = public_symbols
                            .iter()
                            .filter(|symbol| {
                                candidates.iter().any(|candidate| {
                                    immediate_path_member(symbol, candidate).is_some()
                                }) && functions.keys().chain(types.keys()).any(|name| {
                                    name.strip_prefix(symbol.as_str())
                                        .is_some_and(|rest| rest.starts_with("::"))
                                })
                            })
                            .cloned()
                            .collect::<Vec<_>>();
                        for module in public_modules {
                            let name = module.rsplit("::").next().expect("module name");
                            let destination = qualified_name(prefix, name);
                            alias_public_module_members(
                                functions,
                                &module,
                                &destination,
                                public_symbols,
                            );
                            alias_public_module_members(
                                types,
                                &module,
                                &destination,
                                public_symbols,
                            );
                        }
                        continue;
                    }
                    let alias = import.binding_name().expect("single import");
                    if let Some(id) = candidates
                        .iter()
                        .find_map(|candidate| types.get(candidate))
                        .copied()
                    {
                        types.insert(qualified_name(prefix, alias), id);
                    }
                    for module in candidates
                        .iter()
                        .filter(|candidate| public_symbols.contains(*candidate))
                    {
                        let destination = qualified_name(prefix, alias);
                        alias_public_module_members(
                            functions,
                            module,
                            &destination,
                            public_symbols,
                        );
                        alias_public_module_members(types, module, &destination, public_symbols);
                    }
                }
            }
            Stmt::Module {
                name,
                statements: Some(module_statements),
                ..
            } => {
                prefix.push(name.clone());
                collect_use_aliases(
                    module_statements,
                    prefix,
                    declarations,
                    functions,
                    types,
                    public_symbols,
                    resolved,
                );
                prefix.pop();
            }
            _ => {}
        }
    }
}

pub(super) fn collect_public_symbols(
    statements: &[Stmt],
    prefix: &mut Vec<String>,
    output: &mut HashSet<String>,
) {
    for statement in statements {
        let public = statement
            .visibility()
            .is_some_and(|visibility| visibility.is_public());
        if public {
            match statement {
                Stmt::Function { name, .. }
                | Stmt::Struct { name, .. }
                | Stmt::Enum { name, .. }
                | Stmt::TypeAlias { name, .. }
                | Stmt::Module { name, .. } => {
                    output.insert(qualified_name(prefix, name));
                }
                Stmt::Use { imports, .. } => {
                    for import in imports {
                        if let Some(name) = import.binding_name() {
                            output.insert(qualified_name(prefix, name));
                        }
                    }
                }
                _ => {}
            }
        }
        if let Stmt::Module {
            name,
            statements: Some(statements),
            ..
        } = statement
        {
            prefix.push(name.clone());
            collect_public_symbols(statements, prefix, output);
            prefix.pop();
        }
    }
}

fn alias_public_module_members<T: Copy>(
    symbols: &mut HashMap<String, T>,
    source: &str,
    destination: &str,
    public_symbols: &HashSet<String>,
) {
    let prefix = format!("{source}::");
    let aliases = symbols
        .iter()
        .filter_map(|(name, id)| {
            let remainder = name.strip_prefix(&prefix)?;
            public_symbols
                .contains(name)
                .then(|| (format!("{destination}::{remainder}"), *id))
        })
        .collect::<Vec<_>>();
    symbols.extend(aliases);
}

pub(super) fn resolve_anchored_path(
    prefix: &[String],
    package_root: &[String],
    path: &[String],
) -> Option<String> {
    let first = path.first()?.as_str();
    if !matches!(first, "crate" | "self" | "super") {
        return None;
    }
    let mut output = match first {
        "crate" => package_root.to_vec(),
        "self" => {
            if prefix.is_empty() && !package_root.is_empty() {
                package_root.to_vec()
            } else {
                prefix.to_vec()
            }
        }
        "super" => {
            if prefix.len() <= package_root.len() {
                return None;
            }
            let mut output = prefix.to_vec();
            output.pop()?;
            output
        }
        _ => unreachable!(),
    };
    for segment in path.iter().skip(1) {
        match segment.as_str() {
            "crate" => {
                output.clear();
                output.extend_from_slice(package_root);
            }
            "self" => {}
            "super" => {
                if output.len() <= package_root.len() {
                    return None;
                }
                output.pop()?;
            }
            _ => output.push(segment.clone()),
        }
    }
    Some(output.join("::"))
}

pub(super) fn use_resolution_candidates(
    prefix: &[String],
    package_root: &[String],
    path: &[String],
) -> Vec<String> {
    let absolute = path.join("::");
    let mut candidates = Vec::new();
    if let Some(anchored) = resolve_anchored_path(prefix, package_root, path) {
        candidates.push(anchored);
    } else {
        if !prefix.is_empty() {
            candidates.push(format!("{}::{absolute}", prefix.join("::")));
        }
        if !package_root.is_empty() && package_root != prefix {
            candidates.push(format!("{}::{absolute}", package_root.join("::")));
        }
        candidates.push(absolute);
    }
    candidates
}

pub(super) fn immediate_path_member<'a>(name: &'a str, prefix: &str) -> Option<&'a str> {
    let member = if prefix.is_empty() {
        name
    } else {
        name.strip_prefix(prefix)?.strip_prefix("::")?
    };
    (!member.is_empty() && !member.contains("::")).then_some(member)
}

pub(super) fn collect_method_symbols(
    statements: &[Stmt],
    prefix: &mut Vec<String>,
    next_function_id: &mut FunctionId,
    methods: &mut HashMap<String, MethodInfo>,
    resolver: &rils_frontend::semantic::DeclarationTypeResolver,
) {
    for statement in statements {
        match statement {
            Stmt::Impl {
                target,
                trait_name,
                trait_arguments,
                methods: definitions,
                span,
                ..
            } => {
                let target_name = resolver.resolve(target, prefix).to_string();
                let trait_name = trait_name.as_deref().map(|name| {
                    normalized_trait_name(resolver, target, prefix, name, trait_arguments)
                });
                for method in definitions {
                    let info = MethodInfo {
                        function: *next_function_id,
                        receiver: method.parameters.first().and_then(receiver_mode),
                        source: span.source,
                    };
                    *next_function_id += 1;
                    methods.insert(
                        method_key(&target_name, trait_name.as_deref(), &method.name),
                        info,
                    );
                }
            }
            Stmt::Module {
                name,
                statements: Some(module_statements),
                ..
            } => {
                prefix.push(name.clone());
                collect_method_symbols(
                    module_statements,
                    prefix,
                    next_function_id,
                    methods,
                    resolver,
                );
                prefix.pop();
            }
            _ => {}
        }
    }
}

pub(super) fn collect_method_declarations<'a>(
    statements: &'a [Stmt],
    prefix: &mut Vec<String>,
    methods: &HashMap<String, MethodInfo>,
    declarations: &mut Vec<(FunctionId, FunctionDeclaration<'a>)>,
    resolver: &rils_frontend::semantic::DeclarationTypeResolver,
) {
    for statement in statements {
        match statement {
            Stmt::Impl {
                target,
                trait_name,
                generic_parameters,
                methods: definitions,
                trait_arguments,
                span: implementation_span,
                ..
            } => {
                let target_name = resolver.resolve(target, prefix).to_string();
                let trait_instance = trait_name.as_ref().map(|name| {
                    normalized_trait_name(resolver, target, prefix, name, trait_arguments)
                });
                let source_trait = trait_name.as_deref().unwrap_or_default();
                let trait_name = trait_name
                    .as_deref()
                    .map(|name| qualify_symbol(prefix, name));
                for method in definitions {
                    let key = method_key(&target_name, trait_instance.as_deref(), &method.name);
                    let info = methods[&key];
                    declarations.push((
                        info.function,
                        FunctionDeclaration {
                            generic_parameters: generic_parameters
                                .iter()
                                .chain(&method.generic_parameters)
                                .cloned()
                                .collect(),
                            owner_parameter_count: generic_parameters.len(),
                            name: &method.name,
                            name_span: method.name_span,
                            source_method: Some(rils_frontend::semantic::SourceMethodId::new(
                                *implementation_span,
                                source_trait,
                                &method.name,
                            )),
                            qualified_name: qualified_name(
                                method.definition_module.as_deref().unwrap_or(prefix),
                                &method.name,
                            ),
                            parameters: &method.parameters,
                            return_type: method.return_type.as_ref(),
                            body: &method.body,
                            span: method.span,
                            exported: false,
                            trait_type: trait_name.as_ref().map(|name| Type::Named {
                                name: name.clone(),
                                arguments: trait_arguments.clone(),
                            }),
                            self_type: Some(resolver.resolve(target, prefix)),
                        },
                    ));
                }
            }
            Stmt::Module {
                name,
                statements: Some(module_statements),
                ..
            } => {
                prefix.push(name.clone());
                collect_method_declarations(
                    module_statements,
                    prefix,
                    methods,
                    declarations,
                    resolver,
                );
                prefix.pop();
            }
            _ => {}
        }
    }
}

pub(super) fn qualify_symbol(prefix: &[String], name: &str) -> String {
    if prefix.is_empty() || name.contains("::") {
        name.to_string()
    } else {
        qualified_name(prefix, name)
    }
}

pub(super) fn qualified_name(prefix: &[String], name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{}::{name}", prefix.join("::"))
    }
}

pub(super) fn receiver_mode(parameter: &Parameter) -> Option<ReceiverMode> {
    if parameter.name != "self" {
        return None;
    }
    Some(match parameter.type_annotation.as_ref() {
        Some(Type::Reference { mutable, .. }) => ReceiverMode::Reference { mutable: *mutable },
        _ => ReceiverMode::Owned,
    })
}

pub(super) fn method_key(target: &str, trait_name: Option<&str>, method: &str) -> String {
    match trait_name {
        Some(trait_name) => format!("<{target} as {trait_name}>::{method}"),
        None => format!("{target}::{method}"),
    }
}

fn normalized_trait_name(
    resolver: &rils_frontend::semantic::DeclarationTypeResolver,
    target: &Type,
    module: &[String],
    name: &str,
    arguments: &[Type],
) -> String {
    let required = resolver.resolve(
        &Type::Named {
            name: name.to_owned(),
            arguments: arguments.to_vec(),
        },
        module,
    );
    let target = resolver.resolve(target, module);
    resolver
        .trait_instance(&target, &required)
        .unwrap_or(required)
        .to_string()
}

pub(super) fn iterator_methods(
    methods: &HashMap<String, MethodInfo>,
) -> HashMap<String, HirIteratorMethods> {
    let mut iterators = HashMap::<String, HirIteratorMethods>::new();
    for (key, method) in methods {
        let Some(inner) = key.strip_prefix('<') else {
            continue;
        };
        let Some((implementation, method_name)) = inner.rsplit_once(">::") else {
            continue;
        };
        let Some((target, trait_name)) = implementation.rsplit_once(" as ") else {
            continue;
        };
        let trait_name = trait_name.rsplit("::").next().unwrap_or(trait_name);
        let entry = iterators.entry(target.to_string()).or_default();
        match (trait_name, method_name) {
            ("Iterator", "next") => entry.next = Some(method.function),
            ("IntoIterator", "into_iter") => entry.into_iter = Some(method.function),
            _ => {}
        }
    }
    iterators.retain(|_, methods| methods.next.is_some() || methods.into_iter.is_some());
    iterators
}

pub(super) fn trait_implementations(
    methods: &HashMap<String, MethodInfo>,
) -> Vec<HirTraitImplementation> {
    let mut implementations =
        HashMap::<(String, String), (crate::source::SourceId, HashMap<String, FunctionId>)>::new();
    for (key, method) in methods {
        let Some(inner) = key.strip_prefix('<') else {
            continue;
        };
        let Some((implementation, method_name)) = inner.rsplit_once(">::") else {
            continue;
        };
        let Some((target, trait_name)) = implementation.rsplit_once(" as ") else {
            continue;
        };
        implementations
            .entry((target.to_string(), trait_name.to_string()))
            .or_insert_with(|| (method.source, HashMap::new()))
            .1
            .insert(method_name.to_string(), method.function);
    }
    let mut implementations = implementations
        .into_iter()
        .map(
            |((target, trait_name), (source, methods))| HirTraitImplementation {
                target,
                trait_name,
                source,
                methods,
                generic_methods: Vec::new(),
            },
        )
        .collect::<Vec<_>>();
    implementations.sort_by(|left, right| {
        (&left.trait_name, &left.target).cmp(&(&right.trait_name, &right.target))
    });
    implementations
}

pub(super) fn collect_marker_trait_implementations(
    statements: &[Stmt],
    prefix: &mut Vec<String>,
    source: crate::source::SourceId,
    output: &mut Vec<HirTraitImplementation>,
    declarations: &rils_frontend::semantic::DeclarationTypeResolver,
) {
    for statement in statements {
        match statement {
            Stmt::Impl {
                trait_name: Some(trait_name),
                target,
                methods,
                ..
            } if methods.is_empty() => {
                let Type::Named {
                    name: trait_path, ..
                } = declarations.resolve(
                    &Type::Named {
                        name: trait_name.clone(),
                        arguments: vec![],
                    },
                    prefix,
                )
                else {
                    continue;
                };
                let Some(builtin_trait) =
                    rils_frontend::standard_library::builtin_trait_name(&trait_path)
                else {
                    continue;
                };
                if declarations.is_declared_type(&trait_path) {
                    continue;
                }
                let Type::Named { name, .. } = declarations.resolve(target, prefix) else {
                    continue;
                };
                if declarations.declares_trait(&name, &trait_path) {
                    output.push(HirTraitImplementation {
                        target: name,
                        trait_name: builtin_trait.into(),
                        source,
                        methods: HashMap::new(),
                        generic_methods: Vec::new(),
                    });
                }
            }
            Stmt::Module {
                name,
                statements: Some(statements),
                ..
            } => {
                prefix.push(name.clone());
                collect_marker_trait_implementations(
                    statements,
                    prefix,
                    source,
                    output,
                    declarations,
                );
                prefix.pop();
            }
            _ => {}
        }
    }
}

pub(super) fn is_compile_time_declaration(statement: &Stmt) -> bool {
    matches!(
        statement,
        Stmt::Function { .. }
            | Stmt::Struct { .. }
            | Stmt::Enum { .. }
            | Stmt::Impl { .. }
            | Stmt::TypeAlias { .. }
            | Stmt::Trait { .. }
            | Stmt::Use { .. }
    )
}
