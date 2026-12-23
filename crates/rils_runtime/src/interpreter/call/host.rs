//! Host boundaries receive an owned frame, even when a host chooses to borrow it.
use super::*;

impl Interpreter {
    pub(super) fn call_host(
        &mut self,
        function: &crate::value::HostFunction,
        arguments: Vec<Value>,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        self.check_std_capability(&function.name, span)?;
        check_arity(
            &function.name,
            function.min_arity,
            function.max_arity,
            arguments.len(),
            span,
        )?;
        validate_native_arguments(function.signature.as_ref(), &arguments, span)?;
        let arguments = rils_execution::native_arguments::prepare(
            function.signature.as_ref(),
            arguments,
            |value, spec| self.format_value(value, spec, span),
        )?;
        let value = (function.function)(arguments)
            .map_err(|message| self.native_error(&function.name, message, span))?;
        validate_native_return(function.signature.as_ref(), value, span, &function.name)
    }
}
