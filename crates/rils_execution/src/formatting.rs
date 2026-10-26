use rils_frontend::format::{FormatKind, FormatSpec};

use std::rc::Rc;

pub use rils_stdlib::stdlib::fmt::{FormatterBuffer, finish_rendered, format_arguments_with};

use crate::Value;

/// Prepare the shared receiver expected by a formatting trait method.
pub fn receiver_reference(value: &Value) -> Result<Value, String> {
    use crate::value::{ReferenceValue, borrowed::Read};
    if let Some(mut reference) = value.as_reference() {
        loop {
            let nested = reference.with_borrowed_target(|target| match target {
                Read::View(view) if view.layout()?.is_rust_type::<Rc<ReferenceValue>>() => {
                    view.with_rust::<Rc<ReferenceValue>, _>(Rc::clone).map(Some)
                }
                Read::Leaf(leaf) if leaf.is_rust_type::<Rc<ReferenceValue>>() => {
                    leaf.with_rust::<Rc<ReferenceValue>, _>(Rc::clone).map(Some)
                }
                _ => Ok(None),
            })??;
            match nested {
                Some(inner) => reference = inner,
                None => return Ok(Value::from_reference(reference)),
            }
        }
    }
    let slot = Rc::new(std::cell::RefCell::new(
        crate::environment::StorageSlot::uninitialized(false),
    ));
    slot.borrow_mut().initialize(value.clone());
    Ok(Value::from_reference(Rc::new(ReferenceValue::new_storage(
        slot, false,
    ))))
}

pub fn formatter_value(buffer: Rc<FormatterBuffer>) -> Result<Value, String> {
    use rils_value::{DynamicLayout, DynamicType, DynamicValue};
    let ty = crate::Type::named("Formatter");
    let layout = DynamicLayout::of::<rils_stdlib::stdlib::fmt::Formatter>(ty);
    let value = DynamicValue::from_rust(
        layout.clone(),
        rils_stdlib::stdlib::fmt::Formatter::from_buffer(buffer),
    )?;
    crate::value::DynamicObject::new(Rc::new(DynamicType::new(layout)), value).map(Value::Dynamic)
}

pub fn buffer_from_value(value: &Value) -> Result<Rc<FormatterBuffer>, String> {
    use crate::value::borrowed::{Read, with_referent};
    use rils_stdlib::stdlib::fmt::Formatter;
    with_referent(value, |value| match value {
        Read::View(view) => view.with_rust::<Formatter, _>(Formatter::buffer),
        Read::Leaf(leaf) => leaf.with_rust::<Formatter, _>(Formatter::buffer),
        Read::Host(_) => Err("expected native Formatter".into()),
    })?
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

/// The standard formatter success result uses the registered native layouts.
pub fn format_ok() -> Result<Value, String> {
    crate::value::storage::TypedStorageContext::new(&[], &[]).construct_result(
        &crate::Type::Result(
            Box::new(crate::Type::Unit),
            Box::new(crate::Type::named("FormatError")),
        ),
        Ok(Value::from(crate::value::native_unit())),
    )
}
