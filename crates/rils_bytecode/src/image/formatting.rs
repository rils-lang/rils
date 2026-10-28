use super::*;
use rils_frontend::format::{FormatKind, FormatSpec};

impl VirtualMachine<'_> {
    pub(super) fn format_import_arguments(
        &mut self,
        format: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<String, BytecodeError> {
        crate::formatting::format_arguments_with(format, arguments, |value, spec| {
            self.format_value(value, spec, span)
                .map_err(crate::runtime_builtins::NativeCallError::Callback)
        })
        .map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                BytecodeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })
    }

    pub(super) fn format_value(
        &mut self,
        value: &Value,
        spec: &FormatSpec,
        span: Span,
    ) -> Result<String, BytecodeError> {
        if matches!(value, Value::HostObject(_))
            && let Some(formatter) = &self.host_value_formatter
        {
            let kind = match spec.kind {
                FormatKind::Display => Some(crate::HostFormatKind::Display),
                FormatKind::Debug => Some(crate::HostFormatKind::Debug),
                _ => None,
            };
            if let Some(kind) = kind
                && let Some(rendered) = formatter(
                    value,
                    crate::HostFormatSpec {
                        kind,
                        alternate: spec.alternate,
                        precision: spec.precision,
                    },
                )
                .map_err(|message| BytecodeError::new(message, span))?
            {
                return Ok(crate::formatting::finish_rendered(rendered, spec));
            }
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
