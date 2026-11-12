use super::*;
use rils_frontend::format::FormatSpec;

impl VirtualMachine<'_> {
    pub(super) fn format_value(
        &mut self,
        value: &Value,
        spec: &FormatSpec,
        span: Span,
    ) -> Result<String, BytecodeError> {
        if let Some(formatter) = &self.host_value_formatter
            && let Some(rendered) = crate::formatting::format_host(value, spec, formatter.as_ref())
                .map_err(|message| BytecodeError::new(message, span))?
        {
            return Ok(rendered);
        }
        let rendered = crate::formatting::format_script(
            value,
            spec,
            &mut |receiver, trait_name, method, arguments| {
                self.invoke_context_trait(receiver, trait_name, method, arguments, span)
            },
        )
        .map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                BytecodeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })?;
        match rendered {
            Some(rendered) => Ok(rendered),
            None => crate::formatting::format_value(value, spec)
                .map_err(|message| BytecodeError::new(message, span)),
        }
    }
}
