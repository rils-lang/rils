//! Callable signature and capability checks for fully monomorphized bytecode functions.

use super::*;

pub(super) fn check_callable_arguments(
    function: &BytecodeFunction,
    arguments: &[Value],
    span: Span,
) -> Result<(), BytecodeError> {
    for ((required, expected), value) in function
        .parameter_capabilities
        .iter()
        .zip(&function.parameter_types)
        .zip(arguments)
    {
        let Some(required) = required else {
            continue;
        };
        if !value
            .callable()
            .is_some_and(|callable| callable.capability().satisfies(*required))
            || Type::of_value(value).as_ref() != Some(expected)
        {
            return Err(BytecodeError::new(
                "callable argument does not satisfy the function signature or capture capability",
                span,
            ));
        }
    }
    Ok(())
}

pub(super) fn callable_signature(function: &BytecodeFunction, bound_count: usize) -> Type {
    Type::function(
        function.parameter_types[bound_count..].to_vec(),
        function.return_type.clone(),
    )
}
