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
    for parameter in parameters {
        let actual = substitutions
            .get(&parameter.name)
            .cloned()
            .unwrap_or(Type::Unknown);
        for bound in &parameter.bounds {
            let bound = bound.substitute(substitutions);
            let Type::Named {
                name: bound_name, ..
            } = &bound
            else {
                return Err(RuntimeError::new(
                    format!("invalid trait bound `{bound}`"),
                    span,
                ));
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
            let value = values.and_then(|(parameters, arguments)| {
                parameters.iter().zip(arguments).find_map(|(argument_parameter, argument)| {
                    matches!(&argument_parameter.type_annotation, Some(Type::Variable(name)) if name == &parameter.name)
                        .then_some(argument)
                })
            });
            if !type_implements_trait_bound(&actual, &bound, value, environment) {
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

fn type_implements_trait_bound(
    actual: &Type,
    bound: &Type,
    value: Option<&Value>,
    environment: &EnvironmentRef,
) -> bool {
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
        return matches_parameters
            && return_type.as_ref() == expected_return
            && value.is_some_and(|value| {
                super::callable::callable_kind(value).is_some_and(|kind| kind.satisfies(required))
            });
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
    // Native iterator backends still carry Rust-only bounds (e.g. RangeStep).
    // Keep their existing declared iterator protocol until those bounds have a
    // language representation; source impls always go through the shared solver.
    if !matches!(actual, Type::Named { name, .. } if environment.borrow().is_declared_type(name)) {
        if trait_name == "Iterator"
            && rils_frontend::standard_library::builtin_iterator_item_type(actual).is_some()
        {
            return true;
        }
        if trait_name == "IntoIterator"
            && (matches!(actual, Type::Array { .. })
                || rils_frontend::standard_library::builtin_into_iterator_item_type(actual)
                    .is_some()
                || rils_frontend::standard_library::builtin_iterator_item_type(actual).is_some())
        {
            return true;
        }
    }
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
