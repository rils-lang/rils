use super::*;

pub(super) fn resolve_associated_path(
    base: crate::value::Declaration,
    target: &Type,
    member: &str,
    environment: EnvironmentRef,
    owner_environment: EnvironmentRef,
    span: Span,
) -> Result<Value, RuntimeError> {
    let target = owner_environment.borrow().resolve_canonical_type(target);
    let root = target.to_string();
    let owner = match &base {
        crate::value::Declaration::StructType(definition) if definition.opaque_native => {
            Some(definition.name.as_str())
        }
        crate::value::Declaration::EnumType(definition) => Some(definition.name.as_str()),
        crate::value::Declaration::BuiltinType(ty) => {
            rils_frontend::standard_library::builtin_owner_name(ty)
        }
        _ => None,
    };
    if let Some(owner) = owner
        && rils_builtins::builtin_member(owner, member)
            .is_some_and(|member| member.native_symbol.is_some())
    {
        return native_declared_member(owner, member, span);
    }
    if let Some(selector) = builtin_impl_selector(&target, member, &environment) {
        return Ok(selector);
    }
    if let Some(function) = source_associated_method(&target, member, &environment) {
        return Ok(function);
    }
    match base {
        crate::value::Declaration::TypeAlias(alias) => {
            let target = expand_type_aliases(
                &Type::Named {
                    name: alias.name.clone(),
                    arguments: alias
                        .generic_parameters
                        .iter()
                        .map(|parameter| Type::Variable(parameter.name.clone()))
                        .collect(),
                },
                &owner_environment,
                span,
            )?;
            let Type::Named { name, .. } = &target else {
                if let Some(owner) = rils_frontend::standard_library::builtin_owner_name(&target) {
                    return native_declared_member(owner, member, span);
                }
                return Err(RuntimeError::new(
                    format!("type `{target}` has no associated function `{member}`"),
                    span,
                ));
            };
            let path = name.split("::").map(str::to_owned).collect::<Vec<_>>();
            let declaration = owner_environment.borrow().canonical_declaration(name);
            let declaration = match declaration {
                Some(declaration) => declaration,
                None => super::super::execution::resolve_visible_declaration(
                    &path,
                    &owner_environment,
                    span,
                )?,
            };
            resolve_associated_path(
                declaration,
                &target,
                member,
                environment,
                owner_environment,
                span,
            )
        }
        crate::value::Declaration::StructType(definition) => {
            let method = select_method(
                &definition.methods,
                &definition.trait_methods,
                member,
                &target,
            )
            .map_err(|traits| RuntimeError::new(format!("method `{member}` {}", traits), span))?;
            method.map(Value::from_callable).ok_or_else(|| {
                RuntimeError::new(
                    format!("struct `{root}` has no associated function `{member}`"),
                    span,
                )
            })
        }
        crate::value::Declaration::EnumType(definition) => {
            if let Some(method) = select_method(
                &definition.methods,
                &definition.trait_methods,
                member,
                &target,
            )
            .map_err(|traits| RuntimeError::new(format!("method `{member}` {}", traits), span))?
            {
                return Ok(Value::from_callable(method));
            }
            let variant = definition
                .variants
                .iter()
                .find(|variant| enum_variant_name(variant) == member)
                .ok_or_else(|| {
                    RuntimeError::new(format!("enum `{root}` has no variant `{member}`"), span)
                })?;
            match variant {
                EnumVariant::Unit { .. }
                | EnumVariant::Tuple { .. }
                | EnumVariant::Record { .. } => {
                    Ok(Value::from_callable(Rc::new(VariantConstructor {
                        type_definition: definition,
                        variant: member.into(),
                        environment: owner_environment,
                    })))
                }
            }
        }
        crate::value::Declaration::TraitType(definition) => {
            if !definition
                .methods
                .iter()
                .any(|method| method.name == member)
            {
                return Err(RuntimeError::new(
                    format!("trait `{}` has no method `{member}`", definition.name),
                    span,
                ));
            }
            // Standard traits are installed once and may also be imported
            // through module paths or aliases. Preserve their declaration
            // identity when a local trait shadows the same short name.
            let root = crate::environment::Environment::root(&environment);
            let is_builtin = matches!(
                root.borrow().get_declaration(&definition.name),
                Some(crate::value::Declaration::TraitType(ref candidate))
                    if Rc::ptr_eq(candidate, &definition)
            );
            let name = if is_builtin {
                rils_builtins::native_definitions::TRAIT_EXPORTS
                    .iter()
                    .find(|(_, name)| *name == definition.name)
                    .map(|(module, name)| format!("{module}::{name}"))
                    .unwrap_or_else(|| definition.name.clone())
            } else {
                definition.name.clone()
            };
            Ok(Value::from_callable(Rc::new(TraitMethodSelector {
                target: None,
                trait_name: Type::named(name),
                method_name: member.into(),
                environment,
            })))
        }
        _ => Err(RuntimeError::new(
            format!("`{root}` is not a struct or enum type"),
            span,
        )),
    }
}

pub(in crate::interpreter) fn resolve_bound_type_path(
    target: &Type,
    member: &str,
    environment: &EnvironmentRef,
    span: Span,
) -> Result<Value, RuntimeError> {
    let target = expand_resolved_type(target, environment, span)?;
    if let Some(function) = source_associated_method(&target, member, environment) {
        return Ok(function);
    }
    if let Some(selector) = builtin_impl_selector(&target, member, environment) {
        return Ok(selector);
    }
    if let Some((declaration, _)) = rils_frontend::standard_library::builtin_type_arguments(&target)
    {
        return native_declared_member(declaration.path, member, span);
    }
    if let Type::Named { name, .. } = &target {
        let path = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        let declaration =
            super::super::execution::resolve_visible_declaration(&path, environment, span)?;
        return resolve_associated_path(
            declaration,
            &target,
            member,
            environment.clone(),
            environment.clone(),
            span,
        );
    }
    let mut traits = rils_builtins::BUILTINS.iter().filter(|declaration| {
        declaration.kind == rils_builtins::BuiltinKind::Trait
            && declaration
                .members
                .iter()
                .any(|method| method.name == member)
            && type_implements_trait(&target, declaration.path, environment)
    });
    if let Some(declaration) = traits.next()
        && traits.next().is_none()
    {
        return resolve_qualified_path(&target, declaration.path, &[], member, environment, span);
    }
    Err(RuntimeError::new(
        format!(
            "cannot resolve associated function `{target}::{member}`; concrete type arguments are required"
        ),
        span,
    ))
}

fn source_associated_method(
    target: &Type,
    member: &str,
    environment: &EnvironmentRef,
) -> Option<Value> {
    let declarations = environment.borrow().declaration_types();
    let candidates = declarations.member_candidates(target, member)?;
    let eligible = candidates
        .iter()
        .filter(|(_, result)| *result == rils_frontend::semantic::TraitObligation::Satisfied)
        .collect::<Vec<_>>();
    let [(required, _)] = eligible.as_slice() else {
        return None;
    };
    environment
        .borrow()
        .source_trait_method(target, required, member)
        .map(Value::from_callable)
}

fn builtin_impl_selector(
    target: &Type,
    member: &str,
    environment: &EnvironmentRef,
) -> Option<Value> {
    let resolver = environment.borrow().declaration_types();
    let (implementation, _) = resolver.builtin_impl_method(target, None, member)?;
    let required =
        resolver.resolve_canonical(&rils_frontend::builtin_impl_trait(implementation, target)?);
    Some(Value::from_callable(Rc::new(TraitMethodSelector {
        target: Some(target.clone()),
        trait_name: required,
        method_name: member.into(),
        environment: environment.clone(),
    })))
}

fn native_declared_member(owner: &str, member: &str, span: Span) -> Result<Value, RuntimeError> {
    let declaration = rils_builtins::builtin_member(owner, member)
        .ok_or_else(|| RuntimeError::new(format!("{owner} has no `{member}` method"), span))?;
    let symbol = declaration.native_symbol.ok_or_else(|| {
        RuntimeError::new(format!("{owner}::{member} has no native symbol"), span)
    })?;
    if declaration.kind == rils_builtins::BuiltinMemberKind::Constant {
        return crate::runtime_builtins::call_native_owned_symbol(
            symbol,
            Vec::new(),
            &crate::runtime_builtins::NativeOwnedContext::default(),
        )
        .ok_or_else(|| {
            RuntimeError::new(
                format!("{owner}::{member} has no native implementation"),
                span,
            )
        })?
        .map_err(|message| RuntimeError::new(message, span));
    }
    let signature = rils_frontend::standard_library::erased_builtin_member_signature(declaration)
        .ok_or_else(|| {
        RuntimeError::new(format!("{owner}::{member} has no signature"), span)
    })?;
    let arity = signature.parameters.as_ref().map_or(0, Vec::len);
    Ok(Value::from_callable(Rc::new(NativeFunction {
        binding_name: symbol,
        name: symbol,
        min_arity: arity,
        max_arity: arity,
        signature: Some(signature),
        body: NativeFunctionBody::Symbol(symbol),
    })))
}

pub(super) fn resolve_qualified_path(
    target: &Type,
    trait_name: &str,
    trait_arguments: &[Type],
    member: &str,
    environment: &EnvironmentRef,
    span: Span,
) -> Result<Value, RuntimeError> {
    let trait_path = trait_name
        .split("::")
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let trait_value =
        super::super::execution::resolve_visible_declaration(&trait_path, environment, span)?;
    let crate::value::Declaration::TraitType(definition) = trait_value else {
        return Err(RuntimeError::new(
            format!("`{trait_name}` is not a trait"),
            span,
        ));
    };
    if !definition
        .methods
        .iter()
        .any(|method| method.name == member)
    {
        return Err(RuntimeError::new(
            format!("trait `{trait_name}` has no method `{member}`"),
            span,
        ));
    }
    let target = expand_type_aliases(
        &target.substitute(&environment.borrow().type_bindings()),
        environment,
        span,
    )?;
    let required = Type::Named {
        name: definition.name.clone(),
        arguments: trait_arguments
            .iter()
            .map(|argument| {
                environment.borrow().resolve_declaration_type(
                    &argument.substitute(&environment.borrow().type_bindings()),
                )
            })
            .collect(),
    };
    let mut trait_instance = environment
        .borrow()
        .declaration_types()
        .trait_instance(&target, &required)
        .unwrap_or(required);
    if trait_name.contains("::")
        && rils_frontend::standard_library::builtin_trait_name(trait_name).is_some()
        && let Type::Named { name, .. } = &mut trait_instance
    {
        *name = trait_name.to_owned();
    }
    if let Some(function) =
        environment
            .borrow()
            .source_trait_method(&target, &trait_instance, member)
        && function
            .parameters
            .first()
            .is_none_or(|parameter| parameter.name != "self")
    {
        return Ok(Value::from_callable(function));
    }
    Ok(Value::from_callable(Rc::new(TraitMethodSelector {
        target: Some(target),
        trait_name: trait_instance,
        method_name: member.into(),
        environment: environment.clone(),
    })))
}
