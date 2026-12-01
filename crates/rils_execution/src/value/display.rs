use super::Value;
use std::fmt;

#[path = "display/native_view.rs"]
mod native_view;
pub(crate) use native_view::render_registered;

impl fmt::Display for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        format_value(self, formatter, false)
    }
}
impl fmt::Debug for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        format_value(self, formatter, true)
    }
}
fn format_value(value: &Value, formatter: &mut fmt::Formatter<'_>, debug: bool) -> fmt::Result {
    if let Some(callable) = value.callable() {
        return formatter.write_str(&callable.description());
    }
    let spec = native_view::format_spec(formatter, debug);
    if let Some(reference) = value.as_reference() {
        return native_view::format_reference(&reference, formatter, &spec);
    }
    match value {
        Value::HostObject(object) => write!(formatter, "<{}>", object.type_definition.name),
        Value::Native(object) => native_view::format_native(object, formatter, &spec),
        Value::Dynamic(object) => native_view::format_object(object, formatter, &spec),
    }
}
