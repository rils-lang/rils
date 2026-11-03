use super::*;

pub(crate) fn builtin_runtime_member(
    value: &Value,
    name: &str,
) -> Option<(BuiltinMethod, rils_builtins::ReceiverMode)> {
    if rils_execution::value::native_instance::record_definition(value)
        .ok()
        .flatten()
        .is_some()
    {
        return None;
    }
    let ty = receiver_type(value)?;
    if value.host_type_definition().ok()?.is_some() {
        return None;
    }
    let member =
        rils_frontend::standard_library::builtin_member_for_type(&ty, name).or_else(|| {
            crate::value::native_ops::is_iterator(value)
                .then(|| rils_builtins::builtin_member("Iterator", name))
                .flatten()
        });
    if member.is_none()
        && name == "into_iter"
        && value.as_reference().is_none()
        && crate::value::native_ops::is_iterator(value)
    {
        return Some((
            BuiltinMethod::IteratorIdentity,
            rils_builtins::ReceiverMode::Owned,
        ));
    }
    let member = member?;
    let array = matches!(ty, Type::Array { .. });
    if array && !rils_builtins::sequence_view_member(member, value.as_reference().is_none()) {
        return None;
    }
    let method = BuiltinMethod::Native(member.native_symbol?);
    Some((method, member.receiver?))
}

pub(super) fn validate_native_arguments(
    signature: Option<&FunctionSignature>,
    arguments: &[Value],
    span: Span,
) -> Result<(), RuntimeError> {
    let Some(parameters) = signature.and_then(|signature| signature.parameters.as_ref()) else {
        return Ok(());
    };
    for (index, (expected, argument)) in parameters.iter().zip(arguments).enumerate() {
        apply_type(
            Some(expected),
            argument,
            span,
            &format!("native argument {}", index + 1),
        )?;
    }
    Ok(())
}

pub(super) fn validate_native_return(
    signature: Option<&FunctionSignature>,
    value: Value,
    span: Span,
    name: &str,
) -> Result<Value, RuntimeError> {
    let Some(signature) = signature else {
        return Ok(value);
    };
    let actual = Type::of_value(&value).ok_or_else(|| {
        RuntimeError::new(
            format!("return value of `{name}` has no runtime type"),
            span,
        )
    })?;
    let expected = merge_types(&signature.return_type, &actual)
        .or_else(|| {
            signature
                .return_type
                .accepts(&value)
                .then(|| signature.return_type.clone())
        })
        .ok_or_else(|| {
            RuntimeError::new(
                format!(
                    "type mismatch for return value of `{name}`: expected {}, found {actual}",
                    signature.return_type
                ),
                span,
            )
        })?;
    apply_type_owned(
        Some(&expected),
        value,
        span,
        &format!("return value of `{name}`"),
    )
}

pub(crate) fn select_method(
    methods: &std::cell::RefCell<HashMap<String, Rc<UserFunction>>>,
    trait_methods: &std::cell::RefCell<HashMap<String, HashMap<String, Rc<UserFunction>>>>,
    name: &str,
    target: &Type,
) -> Result<Option<Rc<UserFunction>>, String> {
    if let Some(method) = methods.borrow().get(name).cloned() {
        return Ok(Some(method));
    }
    let trait_methods = trait_methods.borrow();
    let eligibility = trait_methods
        .values()
        .find_map(|methods| methods.get(name))
        .and_then(|method| {
            method
                .closure
                .borrow()
                .declaration_types()
                .member_candidates(target, name)
        });
    if let Some(candidates) = &eligibility
        && candidates
            .iter()
            .all(|(_, result)| *result != rils_frontend::semantic::TraitObligation::Satisfied)
    {
        return Err(format!(
            "is unavailable: type `{target}` does not implement required trait; candidates: {}",
            candidates
                .iter()
                .map(|(required, result)| format!("{required} ({result:?})"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let mut candidates = trait_methods
        .iter()
        .filter_map(|(trait_name, methods)| {
            if eligibility.as_ref().is_some_and(|candidates| {
                !candidates.iter().any(|(required, result)| {
                    *result == rils_frontend::semantic::TraitObligation::Satisfied
                        && methods.get(name).is_some_and(|method| {
                            method
                                .closure
                                .borrow()
                                .declaration_types()
                                .trait_implementation_template(target, required)
                                .is_some_and(|template| template.to_string() == *trait_name)
                        })
                })
            }) {
                return None;
            }
            methods
                .get(name)
                .cloned()
                .map(|method| (trait_name.clone(), method))
        })
        .collect::<Vec<_>>();
    match candidates.len() {
        0 => Ok(None),
        1 => Ok(Some(candidates.pop().expect("one candidate").1)),
        _ => {
            let mut traits = candidates
                .into_iter()
                .map(|(trait_name, _)| trait_name)
                .collect::<Vec<_>>();
            traits.sort();
            Err(format!(
                "is ambiguous for `{target}`; candidates come from traits {}",
                traits.join(", ")
            ))
        }
    }
}

pub(super) use rils_execution::runtime_type::receiver_type;
