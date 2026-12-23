use super::*;

mod declarations;
pub(super) use declarations::{expand_resolved_type, expand_source_type, expand_type_aliases};

pub(super) fn validate_named_fields(
    definitions: &[NamedField],
    mut values: HashMap<String, Value>,
    span: Span,
    type_name: &str,
    substitutions: &HashMap<String, Type>,
    environment: &EnvironmentRef,
) -> Result<HashMap<String, Value>, RuntimeError> {
    let context =
        crate::runtime_builtins::NativeOwnedContext::from_environment(&environment.borrow());
    let mut validated = HashMap::new();
    for field in definitions {
        let value = values.remove(&field.name).ok_or_else(|| {
            RuntimeError::new(
                format!(
                    "missing field `{}` when constructing `{type_name}`",
                    field.name
                ),
                span,
            )
        })?;
        let expected = field.type_annotation.substitute(substitutions);
        let value = apply_type_owned(
            Some(&expected),
            value,
            span,
            &format!("{type_name}.{}", field.name),
        )?;
        let value = context
            .storage()
            .apply_declared(value, &expected)
            .map_err(|message| RuntimeError::new(message, span))?;
        validated.insert(field.name.clone(), value);
    }
    if let Some(unexpected) = values.keys().next() {
        return Err(RuntimeError::new(
            format!("unknown field `{unexpected}` for `{type_name}`"),
            span,
        ));
    }
    Ok(validated)
}

pub(super) fn generic_substitutions(parameters: &[GenericParameter]) -> HashMap<String, Type> {
    parameters
        .iter()
        .map(|parameter| (parameter.name.clone(), Type::Unknown))
        .collect()
}

pub(super) fn generic_arguments(
    parameters: &[GenericParameter],
    substitutions: &HashMap<String, Type>,
) -> Vec<Type> {
    parameters
        .iter()
        .map(|parameter| {
            substitutions
                .get(&parameter.name)
                .cloned()
                .unwrap_or(Type::Unknown)
        })
        .collect()
}

pub(super) fn infer_named_fields(
    definitions: &[NamedField],
    values: &HashMap<String, Value>,
    substitutions: &mut HashMap<String, Type>,
    span: Span,
    type_name: &str,
) -> Result<(), RuntimeError> {
    for field in definitions {
        let value = values.get(&field.name).ok_or_else(|| {
            RuntimeError::new(
                format!(
                    "missing field `{}` when constructing `{type_name}`",
                    field.name
                ),
                span,
            )
        })?;
        infer_type_from_value(&field.type_annotation, value, substitutions)
            .map_err(|message| RuntimeError::new(message, span))?;
    }
    Ok(())
}

pub(super) fn infer_type_from_value(
    expected: &Type,
    value: &Value,
    substitutions: &mut HashMap<String, Type>,
) -> Result<(), String> {
    if matches!(value, Value::Native(_) | Value::Dynamic(_)) {
        let actual = Type::of_value(value).ok_or("native argument has no type witness")?;
        return infer_type_from_type(expected, &actual, substitutions)
            .map_err(|message| format!("type mismatch: {message}"));
    }
    match (expected, value) {
        (Type::Variable(name) | Type::BoundVariable { name, .. }, value) => {
            let actual = Type::of_value(value).unwrap_or(Type::Unknown);
            bind_type_variable(name, actual, substitutions)
        }
        (Type::Array { .. } | Type::ArrayParameter { .. } | Type::Tuple(_), value) => {
            let actual = Type::of_value(value).ok_or("cannot infer argument type")?;
            infer_type_from_type(expected, &actual, substitutions)
        }
        (Type::Unknown, _) => Ok(()),
        (expected, value) if expected.accepts(value) => Ok(()),
        (expected, value) => Err(format!(
            "type mismatch: expected {expected}, found {}",
            value.type_name()
        )),
    }
}

pub(super) fn infer_type_from_type(
    expected: &Type,
    actual: &Type,
    substitutions: &mut HashMap<String, Type>,
) -> Result<(), String> {
    crate::types::infer_generic_arguments(expected, actual, substitutions)
}

pub(super) fn bind_type_variable(
    name: &str,
    actual: Type,
    substitutions: &mut HashMap<String, Type>,
) -> Result<(), String> {
    let current = substitutions.get(name).cloned().unwrap_or(Type::Unknown);
    let merged = merge_types(&current, &actual).ok_or_else(|| {
        format!("generic parameter `{name}` inferred as both {current} and {actual}")
    })?;
    substitutions.insert(name.to_owned(), merged);
    Ok(())
}

pub(super) fn validate_generic_bounds(
    parameters: &[GenericParameter],
    substitutions: &HashMap<String, Type>,
    values: Option<(&[Parameter], &[Value])>,
    environment: &EnvironmentRef,
    span: Span,
) -> Result<(), RuntimeError> {
    let templates = values
        .map(|(params, args)| {
            params
                .iter()
                .zip(args)
                .filter_map(|(param, arg)| param.type_annotation.as_ref().map(|ty| (ty, arg)))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    validate_generic_bounds_with_templates(parameters, substitutions, &templates, environment, span)
}

pub(super) fn validate_generic_bounds_with_templates(
    parameters: &[GenericParameter],
    substitutions: &HashMap<String, Type>,
    templates: &[(&Type, &Value)],
    environment: &EnvironmentRef,
    span: Span,
) -> Result<(), RuntimeError> {
    for parameter in parameters {
        let actual = substitutions
            .get(&parameter.name)
            .cloned()
            .unwrap_or(Type::Unknown);
        for bound in &parameter.bounds {
            let bound = environment
                .borrow()
                .resolve_declaration_type(&bound.substitute(substitutions));
            let bound_name = match &bound {
                Type::Named { name, .. } | Type::ConstrainedTrait { name, .. } => name.as_str(),
                _ => {
                    return Err(RuntimeError::new(
                        format!("invalid trait bound `{bound}`"),
                        span,
                    ));
                }
            };
            let trait_value = environment.borrow().get_declaration(bound_name);
            if !matches!(trait_value, Some(crate::value::Declaration::TraitType(_))) {
                if trait_value.is_some() {
                    return Err(RuntimeError::new(format!("`{bound}` is not a trait"), span));
                }
                if rils_frontend::standard_library::builtin_trait_name(bound_name).is_none() {
                    return Err(RuntimeError::new(
                        format!("unknown trait bound `{bound}`"),
                        span,
                    ));
                }
            }
            if actual == Type::Unknown {
                continue;
            }
            if !type_implements_trait_bound(
                &actual,
                &bound,
                &parameter.name,
                templates,
                environment,
            ) {
                return Err(RuntimeError::new(
                    format!(
                        "type `{actual}` does not implement required trait `{bound}` for `{}`",
                        parameter.name
                    ),
                    span,
                ));
            }
        }
    }
    Ok(())
}

fn collect_runtime_callable_capabilities(
    template: &Type,
    value: &Value,
    target_name: &str,
    environment: &EnvironmentRef,
    out: &mut Vec<rils_stdlib::stdlib::ops::CallableTraitKind>,
    depth: usize,
) -> bool {
    if depth >= 8 {
        return false;
    }
    match template {
        Type::Reference { inner, .. } => collect_runtime_callable_capabilities(
            inner,
            value,
            target_name,
            environment,
            out,
            depth + 1,
        ),
        Type::Variable(name) | Type::BoundVariable { name, .. } => {
            if name == target_name {
                if let Some(callable) = value.callable() {
                    out.push(callable.capability());
                } else if let Some(reference) = value.as_reference()
                    && let Ok(Some(capability)) = reference.callable_capability()
                {
                    out.push(capability);
                }
                true
            } else {
                false
            }
        }
        Type::Tuple(elements) => {
            let mut found = false;
            for (index, element) in elements.iter().enumerate() {
                if let Ok(borrowed) =
                    crate::value::native_instance::borrow_field(value, &index.to_string())
                    && collect_runtime_callable_capabilities(
                        element,
                        &borrowed,
                        target_name,
                        environment,
                        out,
                        depth + 1,
                    )
                {
                    found = true;
                }
            }
            found
        }
        Type::Named { name, arguments } => {
            let declaration = environment
                .borrow()
                .canonical_declaration(name)
                .or_else(|| environment.borrow().get_declaration(name));
            let Some(crate::value::Declaration::StructType(definition)) = declaration else {
                return false;
            };
            let subst = definition
                .generic_parameters
                .iter()
                .zip(arguments)
                .map(|(p, arg)| (p.name.clone(), arg.clone()))
                .collect::<HashMap<_, _>>();
            let mut found = false;
            for field in &definition.fields {
                let instantiated = field.type_annotation.substitute(&subst);
                if let Ok(borrowed) =
                    crate::value::native_instance::borrow_field(value, &field.name)
                    && collect_runtime_callable_capabilities(
                        &instantiated,
                        &borrowed,
                        target_name,
                        environment,
                        out,
                        depth + 1,
                    )
                {
                    found = true;
                }
            }
            found
        }
        _ => false,
    }
}

fn type_implements_trait_bound(
    actual: &Type,
    bound: &Type,
    parameter_name: &str,
    templates: &[(&Type, &Value)],
    environment: &EnvironmentRef,
) -> bool {
    if matches!(bound, Type::ConstrainedTrait { .. }) {
        return environment
            .borrow()
            .implements_declared_trait(actual, bound);
    }
    let Type::Named { name, arguments } = bound else {
        return false;
    };
    if let Some(required) = rils_stdlib::stdlib::ops::callable_trait_kind(name) {
        let (
            Type::Function {
                parameters: Some(parameters),
                return_type,
            },
            [expected_parameters, expected_return],
        ) = (actual, arguments.as_slice())
        else {
            return false;
        };
        let matches_parameters = match expected_parameters {
            Type::Unit => parameters.is_empty(),
            Type::Tuple(expected) => parameters == expected,
            _ => false,
        };
        if !matches_parameters || return_type.as_ref() != expected_return {
            return false;
        }
        let mut capabilities = Vec::new();
        let mut found_position = false;
        for (template, value) in templates {
            if collect_runtime_callable_capabilities(
                template,
                value,
                parameter_name,
                environment,
                &mut capabilities,
                0,
            ) {
                found_position = true;
            }
        }
        if !found_position {
            return true;
        }
        return !capabilities.is_empty()
            && capabilities
                .iter()
                .all(|capability| capability.satisfies(required));
    }
    if arguments.is_empty() {
        type_implements_trait(actual, name, environment)
    } else {
        environment
            .borrow()
            .implements_declared_trait(actual, bound)
    }
}

pub(super) fn type_implements_trait(
    actual: &Type,
    trait_name: &str,
    environment: &EnvironmentRef,
) -> bool {
    let canonical_trait = if trait_name.contains("::")
        && rils_frontend::standard_library::builtin_trait_name(trait_name).is_some()
    {
        trait_name.to_owned()
    } else {
        match environment.borrow().get_declaration(trait_name) {
            Some(crate::value::Declaration::TraitType(definition)) => definition.name.clone(),
            _ => trait_name.to_owned(),
        }
    };
    let trait_name = rils_frontend::standard_library::builtin_type_name(&canonical_trait)
        .unwrap_or(&canonical_trait);
    if matches!(actual, Type::Named { name, .. }
        if matches!(environment.borrow().get_declaration(name), Some(crate::value::Declaration::HostType(_))))
        && matches!(trait_name, "Display" | "Debug")
    {
        return true;
    }
    environment
        .borrow()
        .implements_declared_trait(actual, &Type::named(&canonical_trait))
}

pub(super) fn copy_fields_eligible(actual: &Type, environment: &EnvironmentRef) -> bool {
    environment.borrow().copy_fields_eligible(actual)
}

pub(super) fn check_arity(
    name: &str,
    minimum: usize,
    maximum: usize,
    actual: usize,
    span: Span,
) -> Result<(), RuntimeError> {
    if (minimum..=maximum).contains(&actual) {
        Ok(())
    } else if minimum == maximum {
        Err(RuntimeError::new(
            format!("`{name}` expects {minimum} arguments, received {actual}"),
            span,
        ))
    } else if maximum == usize::MAX {
        Err(RuntimeError::new(
            format!("`{name}` expects at least {minimum} argument(s), received {actual}"),
            span,
        ))
    } else if minimum == 0 {
        Err(RuntimeError::new(
            format!("`{name}` expects at most {maximum} argument(s), received {actual}"),
            span,
        ))
    } else {
        Err(RuntimeError::new(
            format!("`{name}` expects {minimum} to {maximum} arguments, received {actual}"),
            span,
        ))
    }
}

pub(super) fn apply_type(
    expected: Option<&crate::types::Type>,
    value: &Value,
    span: Span,
    subject: &str,
) -> Result<Value, RuntimeError> {
    if let Some(expected) = expected {
        return expected.constrain(value).ok_or_else(|| {
            RuntimeError::new(
                format!(
                    "type mismatch for `{subject}`: expected {expected}, found {}",
                    value.type_name()
                ),
                span,
            )
        });
    }
    Ok(value.clone())
}

pub(super) fn apply_type_owned(
    expected: Option<&crate::types::Type>,
    value: Value,
    span: Span,
    subject: &str,
) -> Result<Value, RuntimeError> {
    let Some(expected) = expected else {
        return Ok(value);
    };
    let found = value.type_name();
    value.constrain_owned(expected).ok_or_else(|| {
        RuntimeError::new(
            format!("type mismatch for `{subject}`: expected {expected}, found {found}"),
            span,
        )
    })
}
