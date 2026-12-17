//! Structural formatting of language aggregates through borrowed child views.

use std::fmt;

use rils_native::FormatChild;
use rils_syntax::{
    Type,
    format::{FormatKind, FormatSpec},
};
use rils_value::{DynamicLayout, DynamicValueRef};

pub(super) fn matches(layout: &DynamicLayout) -> bool {
    match layout.rils_type() {
        Type::Unit => true,
        Type::Named { .. } => {
            !crate::stdlib::num::handles_format(layout.rils_type())
                && !crate::stdlib::str_slice::parse::handles_format(layout.rils_type())
                && !crate::stdlib::env::handles_format(layout.rils_type())
                && !crate::stdlib::process::handles_format(layout.rils_type())
                && !crate::stdlib::time::handles_format(layout.rils_type())
                && !crate::stdlib::path::handles_format(layout.rils_type())
                && (layout.is_variant() || layout.record_fields().is_some())
        }
        Type::Tuple(_) | Type::Array { .. } => layout.field_count().is_some(),
        _ => false,
    }
}

pub(super) fn format(
    view: &DynamicValueRef<'_>,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
    child: FormatChild<'_>,
) -> Result<fmt::Result, String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for a structural value".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for a structural value".into());
    }
    let child_spec = FormatSpec {
        kind: spec.kind,
        alternate: spec.alternate,
        ..FormatSpec::default()
    };
    Ok(render(view, formatter, &child_spec, child))
}

fn render(
    view: &DynamicValueRef<'_>,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
    child: FormatChild<'_>,
) -> fmt::Result {
    let layout = view.layout().map_err(|_| fmt::Error)?;
    match layout.rils_type() {
        Type::Unit => formatter.write_str("()"),
        Type::Named { name, .. } if layout.is_variant() => {
            let index = view.variant_index().map_err(|_| fmt::Error)?;
            let variant = layout.variant_name(index).ok_or(fmt::Error)?;
            let payload = view.variant_payload().map_err(|_| fmt::Error)?;
            let payload_layout = payload.layout().map_err(|_| fmt::Error)?;
            if matches!(payload_layout.rils_type(), Type::Unit) {
                return write!(formatter, "{name}::{variant}");
            }
            if matches!(payload_layout.rils_type(), Type::Named { .. }) {
                return child(payload, formatter, spec);
            }
            write!(formatter, "{name}::{variant}")?;
            if matches!(payload_layout.rils_type(), Type::Tuple(_)) {
                render_fields(&payload, formatter, spec, child, false)
            } else {
                child(payload, formatter, spec)
            }
        }
        _ => render_fields(view, formatter, spec, child, true),
    }
}

fn render_fields(
    view: &DynamicValueRef<'_>,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
    child: FormatChild<'_>,
    tuple_trailing_comma: bool,
) -> fmt::Result {
    let layout = view.layout().map_err(|_| fmt::Error)?;
    let count = layout.field_count().ok_or(fmt::Error)?;
    let (prefix, open, close, named) = match layout.rils_type() {
        Type::Named { name, .. } => (name.as_str(), " { ", " }", true),
        Type::Tuple(_) => ("", "(", ")", false),
        Type::Array { .. } => ("", "[", "]", false),
        _ => return Err(fmt::Error),
    };
    formatter.write_str(prefix)?;
    formatter.write_str(open)?;
    for index in 0..count {
        if index > 0 {
            formatter.write_str(", ")?;
        }
        if named {
            write!(
                formatter,
                "{}: ",
                layout.record_fields().ok_or(fmt::Error)?[index].name()
            )?;
        }
        match view.field(index) {
            Ok(value) => child(value, formatter, spec)?,
            Err(_) => formatter.write_str("<moved>")?,
        }
    }
    if tuple_trailing_comma && matches!(layout.rils_type(), Type::Tuple(_)) && count == 1 {
        formatter.write_str(",")?;
    }
    formatter.write_str(close)
}
