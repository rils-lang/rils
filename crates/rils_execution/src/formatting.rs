use rils_frontend::format::{FormatKind, FormatSpec};

pub use rils_stdlib::stdlib::fmt::{finish_rendered, format_arguments_with};

use crate::Value;

/// Invoke a script formatting trait using the standard library's context policy.
pub fn format_script<E>(
    value: &Value,
    spec: &FormatSpec,
    callback: &mut crate::runtime_builtins::TraitCallback<'_, E>,
) -> Result<Option<String>, crate::runtime_builtins::NativeCallError<E>> {
    let mut context =
        crate::runtime_builtins::context_call::Context::new(std::slice::from_ref(value), callback)?;
    rils_stdlib::stdlib::fmt::context::format_script(&mut context, value, spec)
}

pub fn format_arguments(format: &str, arguments: &[Value]) -> Result<String, String> {
    format_arguments_with(format, arguments, format_value)
}

pub fn format_value(value: &Value, spec: &FormatSpec) -> Result<String, String> {
    let rendered = render_value(value, spec)?;
    Ok(finish_rendered(rendered, spec))
}

fn render_value(value: &Value, spec: &FormatSpec) -> Result<String, String> {
    if spec.kind == FormatKind::Display {
        let receiver_type = crate::runtime_type::receiver_type(value);
        if !crate::value::native_ops::has_method(value, crate::value::native_ops::DISPLAY)?
            && !receiver_type.as_ref().is_some_and(|ty| {
                rils_frontend::format_traits::implements(ty, "Display", &|_, _| false)
            })
            && value.host_type_definition()?.is_none()
        {
            return Err(format!(
                "type `{}` does not implement required trait `Display`",
                value.type_name()
            ));
        }
    }
    if let Some(rendered) = crate::value::display::render_registered(value, spec)? {
        return Ok(rendered);
    }
    match spec.kind {
        FormatKind::Display if spec.precision.is_some() => Err(format!(
            "format precision is not supported for `{}`",
            value.type_name()
        )),
        FormatKind::Display => Ok(value.to_string()),
        FormatKind::Debug if spec.alternate => Ok(format!("{value:#?}")),
        FormatKind::Debug => Ok(format!("{value:?}")),
        _ => Err(format!(
            "format kind is not supported for `{}`",
            value.type_name()
        )),
    }
}
