//! Expands trait method bodies into implementations before shared analysis.

use std::collections::HashMap;
mod bytecode;
mod project;
mod registry;
pub(crate) mod substitution;
pub(crate) use bytecode::cached_trait_default_deps;
pub use bytecode::{append_bytecode_trait_defaults, append_reachable_bytecode_trait_defaults};
pub(crate) use project::expand_project;
use registry::builtin_defaults;
pub use registry::{
    builtin_default_function_name, builtin_trait_default, specialize_builtin_trait_default,
};

use crate::{
    ast::{AssociatedType, Block, ImplMethod, Program, Stmt, TraitMethod},
    types::Type,
};

pub(crate) fn expand(program: &mut Program, source_tokens: &[rils_syntax::token::Token]) {
    let mut defaults = builtin_defaults().clone();
    let mut local_trait_spans = HashMap::new();
    let resolver = crate::semantic::DeclarationTypeResolver::from_programs([(&[][..], &*program)]);
    collect_local_defaults(
        &program.statements,
        &[],
        &mut defaults,
        &mut local_trait_spans,
    );
    expand_statements(
        &mut program.statements,
        &defaults,
        &local_trait_spans,
        &resolver,
        &[],
        &|_| source_tokens,
        &mut program.generated_sources,
    );
}

fn collect_local_defaults(
    statements: &[Stmt],
    module: &[String],
    defaults: &mut HashMap<String, Vec<TraitMethod>>,
    local_trait_spans: &mut HashMap<String, rils_syntax::Span>,
) {
    for statement in statements {
        match statement {
            Stmt::Trait {
                name,
                methods,
                span,
                ..
            } => {
                let name = crate::semantic::source_type_path(module, name);
                defaults.insert(name.clone(), methods.clone());
                local_trait_spans.insert(name, *span);
            }
            Stmt::Module {
                name,
                statements: Some(children),
                ..
            } => {
                let mut module = module.to_vec();
                module.push(name.clone());
                collect_local_defaults(children, &module, defaults, local_trait_spans);
            }
            _ => {}
        }
    }
}

fn expand_statements<'a>(
    statements: &mut [Stmt],
    defaults: &HashMap<String, Vec<TraitMethod>>,
    local_trait_spans: &HashMap<String, rils_syntax::Span>,
    resolver: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
    tokens_for_source: &dyn Fn(rils_syntax::SourceId) -> &'a [rils_syntax::token::Token],
    generated_sources: &mut Vec<rils_syntax::SourceFile>,
) {
    for statement in statements {
        match statement {
            Stmt::Impl {
                trait_name: Some(trait_name),
                trait_arguments,
                target,
                associated_types,
                methods,
                span,
                ..
            } => {
                let canonical = resolver
                    .resolve(&Type::named(trait_name.as_str()), module)
                    .to_string();
                let name = if resolver.is_declared_type(&canonical) {
                    canonical.as_str()
                } else {
                    crate::standard_library::builtin_trait_name(&canonical).unwrap_or(&canonical)
                };
                if let Some(provided) = defaults.get(name) {
                    // Preparing an already complete impl must not allocate another
                    // synthetic source and change the owning module's syntax.
                    let mut missing = provided
                        .iter()
                        .filter(|method| {
                            method.body.is_some()
                                && !methods.iter().any(|item| item.name == method.name)
                        })
                        .map(|method| method.name.as_str())
                        .collect::<std::collections::HashSet<_>>();
                    if missing.is_empty() {
                        continue;
                    }
                    let unique_methods = local_trait_spans
                        .get(name)
                        .and_then(|trait_span| {
                            local_methods_for_impl(
                                name,
                                *trait_span,
                                span.source,
                                tokens_for_source(trait_span.source),
                                generated_sources,
                            )
                        })
                        .or_else(|| builtin_methods_for_impl(name, span.source, generated_sources));
                    for method in unique_methods.as_ref().unwrap_or(provided) {
                        if let Some(body) = &method.body
                            && missing.remove(method.name.as_str())
                        {
                            let mut body = body.clone();
                            let target = resolver.resolve(target, module);
                            let required = Type::Named {
                                name: name.to_owned(),
                                arguments: trait_arguments
                                    .iter()
                                    .map(|ty| resolver.resolve(ty, module))
                                    .collect(),
                            };
                            let instance = resolver
                                .trait_instance(&target, &required)
                                .unwrap_or(required);
                            let mut bindings = match (&instance, resolver.trait_parameters(name)) {
                                (Type::Named { arguments, .. }, Some(parameters)) => parameters
                                    .into_iter()
                                    .map(|p| p.name)
                                    .zip(arguments.iter().cloned())
                                    .collect(),
                                _ => HashMap::new(),
                            };
                            bindings.insert("Self".into(), target.clone());
                            let definition_module =
                                local_trait_spans.contains_key(name).then(|| {
                                    name.rsplit_once("::").map_or_else(Vec::new, |(module, _)| {
                                        module.split("::").map(str::to_owned).collect::<Vec<_>>()
                                    })
                                });
                            let associated_types = associated_types
                                .iter()
                                .cloned()
                                .map(|mut associated| {
                                    associated.value = associated
                                        .value
                                        .as_ref()
                                        .map(|ty| resolver.resolve(ty, module));
                                    associated
                                })
                                .collect::<Vec<_>>();
                            let signature_type = |ty: Type| {
                                let ty = definition_module.as_ref().map_or_else(
                                    || ty.clone(),
                                    |module| resolver.resolve(&ty, module),
                                );
                                resolve_associated_type(ty, &target, trait_name, &associated_types)
                                    .substitute(&bindings)
                            };
                            resolve_block_types(&mut body, &target, trait_name, &associated_types);
                            substitution::block(&mut body, &bindings);
                            methods.push(ImplMethod {
                                definition_module: definition_module.clone(),
                                visibility: crate::ast::Visibility::Private,
                                attributes: Vec::new(),
                                name: method.name.clone(),
                                name_span: method.name_span,
                                generic_parameters: method
                                    .generic_parameters
                                    .iter()
                                    .cloned()
                                    .map(|mut parameter| {
                                        parameter.bounds = parameter
                                            .bounds
                                            .into_iter()
                                            .map(signature_type)
                                            .collect();
                                        parameter
                                    })
                                    .collect(),
                                parameters: method
                                    .parameters
                                    .iter()
                                    .cloned()
                                    .map(|mut parameter| {
                                        parameter.type_annotation =
                                            parameter.type_annotation.map(signature_type);
                                        parameter
                                    })
                                    .collect(),
                                return_type: method.return_type.clone().map(signature_type),
                                body,
                                span: method.span,
                            });
                        }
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
                expand_statements(
                    children,
                    defaults,
                    local_trait_spans,
                    resolver,
                    &module,
                    tokens_for_source,
                    generated_sources,
                );
            }
            _ => {}
        }
    }
}

fn builtin_methods_for_impl(
    name: &str,
    owner_source: rils_syntax::SourceId,
    generated_sources: &mut Vec<rils_syntax::SourceFile>,
) -> Option<Vec<TraitMethod>> {
    let source = rils_builtins::BUILTINS
        .iter()
        .find(|declaration| {
            declaration.kind == rils_builtins::BuiltinKind::Trait
                && declaration.path.rsplit("::").next() == Some(name)
        })?
        .source?;
    let source_id = generated_source_id("stdlib", name, owner_source, generated_sources);
    let tokens = rils_syntax::lex_with_source_id(source, source_id)
        .expect("generated trait source must lex");
    rils_syntax::parser::parse_builtin_declarations(tokens)
        .expect("generated trait source must parse")
        .statements
        .into_iter()
        .find_map(|statement| match statement {
            Stmt::Trait { methods, .. } => Some(methods),
            _ => None,
        })
}

fn local_methods_for_impl(
    name: &str,
    trait_span: rils_syntax::Span,
    owner_source: rils_syntax::SourceId,
    source_tokens: &[rils_syntax::token::Token],
    generated_sources: &mut Vec<rils_syntax::SourceFile>,
) -> Option<Vec<TraitMethod>> {
    let source_id = generated_source_id("trait", name, owner_source, generated_sources);
    let tokens = source_tokens
        .iter()
        .filter(|token| {
            token.span.source == trait_span.source
                && token.span.start >= trait_span.start
                && token.span.end <= trait_span.end
        })
        .cloned()
        .map(|mut token| {
            token.span.source = source_id;
            token
        })
        .collect();
    rils_syntax::parse(tokens)
        .expect("source trait was already parsed")
        .statements
        .into_iter()
        .find_map(|statement| match statement {
            Stmt::Trait { methods, .. } => Some(methods),
            _ => None,
        })
}

pub(crate) fn generated_source_id(
    origin: &str,
    name: &str,
    owner_source: rils_syntax::SourceId,
    generated_sources: &mut Vec<rils_syntax::SourceFile>,
) -> rils_syntax::SourceId {
    let serial = u32::try_from(generated_sources.len() + 1).expect("too many generated sources");
    assert!(serial <= u16::MAX.into(), "too many generated sources");
    let source_id = rils_syntax::SourceId(
        rils_syntax::SourceId::GENERATED_BIT | ((owner_source.0 & 0x7fff) << 16) | serial,
    );
    generated_sources.push(rils_syntax::SourceFile {
        id: source_id,
        name: format!(
            "<{origin}:{name}:source:{}:default:{serial}>",
            owner_source.0
        ),
    });
    source_id
}

pub(crate) fn resolve_block_types(
    block: &mut Block,
    target: &Type,
    trait_name: &str,
    associated_types: &[AssociatedType],
) {
    for statement in &mut block.statements {
        match statement {
            Stmt::Let {
                type_annotation,
                initializer,
                else_branch,
                ..
            } => {
                if let Some(ty) = type_annotation.take() {
                    *type_annotation = Some(resolve_associated_type(
                        ty,
                        target,
                        trait_name,
                        associated_types,
                    ));
                }
                resolve_expr_types(initializer, target, trait_name, associated_types);
                if let Some(else_branch) = else_branch {
                    resolve_block_types(else_branch, target, trait_name, associated_types);
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                resolve_expr_types(condition, target, trait_name, associated_types);
                resolve_block_types(body, target, trait_name, associated_types);
            }
            Stmt::WhileLet { value, body, .. } => {
                resolve_expr_types(value, target, trait_name, associated_types);
                resolve_block_types(body, target, trait_name, associated_types);
            }
            Stmt::For { iterable, body, .. } => {
                resolve_expr_types(iterable, target, trait_name, associated_types);
                resolve_block_types(body, target, trait_name, associated_types);
            }
            Stmt::Loop { body, .. } => {
                resolve_block_types(body, target, trait_name, associated_types);
            }
            Stmt::Return { value, .. } | Stmt::Break { value, .. } => {
                if let Some(value) = value {
                    resolve_expr_types(value, target, trait_name, associated_types);
                }
            }
            Stmt::Expr { expression, .. } => {
                resolve_expr_types(expression, target, trait_name, associated_types);
            }
            _ => {}
        }
    }
}

fn resolve_expr_types(
    expr: &mut crate::ast::Expr,
    target: &Type,
    trait_name: &str,
    associated_types: &[AssociatedType],
) {
    use crate::ast::Expr;
    let resolve = |ty: Type| resolve_associated_type(ty, target, trait_name, associated_types);
    match expr {
        Expr::QualifiedPath {
            target: path_target,
            trait_arguments,
            ..
        } => {
            *path_target = resolve(std::mem::replace(path_target, Type::Unknown));
            for ty in trait_arguments {
                *ty = resolve(std::mem::replace(ty, Type::Unknown));
            }
        }
        Expr::GenericPath {
            owner_arguments,
            arguments,
            ..
        } => {
            for ty in owner_arguments {
                *ty = resolve(std::mem::replace(ty, Type::Unknown));
            }
            for ty in arguments {
                *ty = resolve(std::mem::replace(ty, Type::Unknown));
            }
        }
        Expr::Cast {
            operand,
            target: cast_target,
            ..
        } => {
            *cast_target = resolve(std::mem::replace(cast_target, Type::Unknown));
            resolve_expr_types(operand, target, trait_name, associated_types);
        }
        Expr::Member {
            object, arguments, ..
        } => {
            resolve_expr_types(object, target, trait_name, associated_types);
            for ty in arguments {
                *ty = resolve(std::mem::replace(ty, Type::Unknown));
            }
        }
        Expr::Try {
            operand: object, ..
        }
        | Expr::Borrow { target: object, .. }
        | Expr::Unary {
            operand: object, ..
        } => resolve_expr_types(object, target, trait_name, associated_types),
        Expr::Index {
            object: left,
            index: right,
            ..
        }
        | Expr::Assign {
            target: left,
            value: right,
            ..
        }
        | Expr::Binary { left, right, .. }
        | Expr::Logical { left, right, .. }
        | Expr::Range {
            start: left,
            end: right,
            ..
        } => {
            resolve_expr_types(left, target, trait_name, associated_types);
            resolve_expr_types(right, target, trait_name, associated_types);
        }
        Expr::Tuple { elements, .. } => {
            for element in elements {
                resolve_expr_types(element, target, trait_name, associated_types);
            }
        }
        Expr::Array {
            elements, repeat, ..
        } => {
            for element in elements {
                resolve_expr_types(element, target, trait_name, associated_types);
            }
            if let Some(repeat) = repeat {
                resolve_expr_types(repeat, target, trait_name, associated_types);
            }
        }
        Expr::RecordLiteral { fields, .. } => {
            for field in fields {
                resolve_expr_types(&mut field.value, target, trait_name, associated_types);
            }
        }
        Expr::Call {
            callee, arguments, ..
        } => {
            resolve_expr_types(callee, target, trait_name, associated_types);
            for argument in arguments {
                resolve_expr_types(argument, target, trait_name, associated_types);
            }
        }
        Expr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            resolve_expr_types(condition, target, trait_name, associated_types);
            resolve_block_types(then_branch, target, trait_name, associated_types);
            if let Some(branch) = else_branch {
                resolve_expr_types(branch, target, trait_name, associated_types);
            }
        }
        Expr::IfLet {
            value,
            then_branch,
            else_branch,
            ..
        } => {
            resolve_expr_types(value, target, trait_name, associated_types);
            resolve_block_types(then_branch, target, trait_name, associated_types);
            if let Some(branch) = else_branch {
                resolve_expr_types(branch, target, trait_name, associated_types);
            }
        }
        Expr::Match { value, arms, .. } => {
            resolve_expr_types(value, target, trait_name, associated_types);
            for arm in arms {
                if let Some(guard) = &mut arm.guard {
                    resolve_expr_types(guard, target, trait_name, associated_types);
                }
                resolve_expr_types(&mut arm.expression, target, trait_name, associated_types);
            }
        }
        Expr::Closure {
            parameters,
            return_type,
            body,
            ..
        } => {
            for parameter in parameters {
                if let Some(ty) = &mut parameter.type_annotation {
                    *ty = resolve_associated_type(ty.clone(), target, trait_name, associated_types);
                }
            }
            if let Some(ret) = return_type {
                *ret = resolve_associated_type(ret.clone(), target, trait_name, associated_types);
            }
            resolve_block_types(body, target, trait_name, associated_types);
        }
        Expr::Block(body) => resolve_block_types(body, target, trait_name, associated_types),
        Expr::Literal { .. } | Expr::Variable { .. } | Expr::Path { .. } => {}
    }
}

pub(crate) fn resolve_associated_type(
    ty: Type,
    target: &Type,
    trait_name: &str,
    associated_types: &[AssociatedType],
) -> Type {
    match ty {
        Type::Associated {
            base,
            trait_name: projection_trait,
            trait_arguments,
            name,
            arguments,
        } if matches!(base.as_ref(), Type::Named { name, arguments } if name == "Self" && arguments.is_empty())
            && projection_trait.as_deref().is_none_or(|projection| {
                projection.rsplit("::").next() == trait_name.rsplit("::").next()
            })
            && arguments.is_empty() =>
        {
            associated_types
                .iter()
                .find(|associated| associated.name == name)
                .and_then(|associated| associated.value.clone())
                .unwrap_or(Type::Associated {
                    base: Box::new(target.clone()),
                    trait_name: projection_trait,
                    trait_arguments,
                    name,
                    arguments,
                })
        }
        Type::Named { name, arguments } if name == "Self" && arguments.is_empty() => target.clone(),
        Type::Option(inner) => Type::Option(Box::new(resolve_associated_type(
            *inner,
            target,
            trait_name,
            associated_types,
        ))),
        Type::Result(ok, error) => Type::Result(
            Box::new(resolve_associated_type(
                *ok,
                target,
                trait_name,
                associated_types,
            )),
            Box::new(resolve_associated_type(
                *error,
                target,
                trait_name,
                associated_types,
            )),
        ),
        Type::Reference { mutable, inner } => Type::Reference {
            mutable,
            inner: Box::new(resolve_associated_type(
                *inner,
                target,
                trait_name,
                associated_types,
            )),
        },
        Type::Tuple(elements) => Type::Tuple(
            elements
                .into_iter()
                .map(|element| {
                    resolve_associated_type(element, target, trait_name, associated_types)
                })
                .collect(),
        ),
        Type::Array { element, length } => Type::Array {
            element: Box::new(resolve_associated_type(
                *element,
                target,
                trait_name,
                associated_types,
            )),
            length,
        },
        Type::ArrayParameter { element, length } => Type::ArrayParameter {
            element: Box::new(resolve_associated_type(
                *element,
                target,
                trait_name,
                associated_types,
            )),
            length,
        },
        Type::Slice(element) => Type::Slice(Box::new(resolve_associated_type(
            *element,
            target,
            trait_name,
            associated_types,
        ))),
        Type::Function {
            parameters,
            return_type,
        } => Type::Function {
            parameters: parameters.map(|parameters| {
                parameters
                    .into_iter()
                    .map(|parameter| {
                        resolve_associated_type(parameter, target, trait_name, associated_types)
                    })
                    .collect()
            }),
            return_type: Box::new(resolve_associated_type(
                *return_type,
                target,
                trait_name,
                associated_types,
            )),
        },
        Type::Named { name, arguments } => Type::Named {
            name,
            arguments: arguments
                .into_iter()
                .map(|argument| {
                    resolve_associated_type(argument, target, trait_name, associated_types)
                })
                .collect(),
        },
        Type::ConstrainedTrait {
            name,
            arguments,
            bindings,
        } => Type::ConstrainedTrait {
            name,
            arguments: arguments
                .into_iter()
                .map(|argument| {
                    resolve_associated_type(argument, target, trait_name, associated_types)
                })
                .collect(),
            bindings: bindings
                .into_iter()
                .map(|(item, ty)| {
                    (
                        item,
                        resolve_associated_type(ty, target, trait_name, associated_types),
                    )
                })
                .collect(),
        },
        Type::Associated {
            base,
            trait_name: projection_trait,
            trait_arguments,
            name,
            arguments,
        } => Type::Associated {
            base: Box::new(resolve_associated_type(
                *base,
                target,
                trait_name,
                associated_types,
            )),
            trait_name: projection_trait,
            trait_arguments: trait_arguments
                .into_iter()
                .map(|argument| {
                    resolve_associated_type(argument, target, trait_name, associated_types)
                })
                .collect(),
            name,
            arguments: arguments
                .into_iter()
                .map(|argument| {
                    resolve_associated_type(argument, target, trait_name, associated_types)
                })
                .collect(),
        },
        Type::BoundVariable { name, bounds } => Type::BoundVariable {
            name,
            bounds: bounds
                .into_iter()
                .map(|bound| resolve_associated_type(bound, target, trait_name, associated_types))
                .collect(),
        },
        other => other,
    }
}
