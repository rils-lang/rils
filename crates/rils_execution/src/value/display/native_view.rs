//! Formatting borrowed composed layouts without cloning their children.

use std::fmt::{self, Formatter};

use rils_frontend::format::{FormatKind, FormatSpec};
use rils_value::DynamicValueRef;

use crate::Type;

use super::super::{DynamicObject, Value, record_codec::NativeRecordCodec};

pub(super) fn format_spec(formatter: &Formatter<'_>, debug: bool) -> FormatSpec {
    FormatSpec {
        kind: if debug {
            FormatKind::Debug
        } else {
            FormatKind::Display
        },
        alternate: formatter.alternate(),
        ..FormatSpec::default()
    }
}

pub(super) fn format_native(
    object: &super::super::NativeObject,
    formatter: &mut Formatter<'_>,
    spec: &FormatSpec,
) -> fmt::Result {
    if uses_native_method(spec)
        && object
            .descriptor()
            .has_method(super::super::native_ops::DISPLAY)
    {
        return format_native_method(object, formatter);
    }
    object
        .with_leaf(|leaf| {
            match rils_stdlib::native::registry().format_leaf(&leaf, formatter, spec) {
                Some(result) => result.map_err(|_| fmt::Error)?,
                None => format_native_method(object, formatter),
            }
        })
        .map_err(|_| fmt::Error)?
}

fn format_native_method(
    object: &super::super::NativeObject,
    formatter: &mut Formatter<'_>,
) -> fmt::Result {
    format_native_output(
        object.call(super::super::native_ops::DISPLAY, &[]),
        object.descriptor().rils_type(),
        formatter,
    )
}

fn format_native_output(
    result: Option<Result<Value, String>>,
    ty: &Type,
    formatter: &mut Formatter<'_>,
) -> fmt::Result {
    match result {
        Some(Ok(value)) => value
            .with_ref::<String, _>(|text| formatter.write_str(text))
            .unwrap_or_else(|_| write!(formatter, "<{ty}>")),
        _ => write!(formatter, "<{ty}>"),
    }
}

pub(super) fn format_reference(
    reference: &super::super::ReferenceValue,
    formatter: &mut Formatter<'_>,
    spec: &FormatSpec,
) -> fmt::Result {
    use super::super::{ReferenceValue, borrowed::Read};
    use std::rc::Rc;
    let codec = match reference.native_codec() {
        Ok(codec) => codec,
        Err(_) => return formatter.write_str("<invalid reference>"),
    };
    match reference.with_borrowed_target(|value| match value {
        Read::View(view) => format_view(view, formatter, spec, true, codec.as_deref()),
        Read::Host(object) => write!(formatter, "<{}>", object.type_definition.name),
        Read::Leaf(leaf) if leaf.is_rust_type::<Rc<ReferenceValue>>() => leaf
            .with_rust::<Rc<ReferenceValue>, _>(|reference| {
                format_reference(reference, formatter, spec)
            })
            .map_err(|_| fmt::Error)?,
        Read::Leaf(leaf) => {
            if uses_native_method(spec)
                && reference
                    .has_native_method(super::super::native_ops::DISPLAY)
                    .map_err(|_| fmt::Error)?
            {
                return format_native_output(
                    Some(reference.call_native(super::super::native_ops::DISPLAY, &[])),
                    leaf.rils_type(),
                    formatter,
                );
            }
            if let Some(result) =
                rils_stdlib::native::registry().format_leaf(&leaf, formatter, spec)
            {
                return result.map_err(|_| fmt::Error)?;
            }
            format_native_output(
                Some(reference.call_native(super::super::native_ops::DISPLAY, &[])),
                leaf.rils_type(),
                formatter,
            )
        }
    }) {
        Ok(result) => result,
        Err(_) => formatter.write_str("<invalid reference>"),
    }
}

pub(super) fn format_object(
    object: &DynamicObject,
    formatter: &mut Formatter<'_>,
    spec: &FormatSpec,
) -> fmt::Result {
    let codec = object.descriptor().metadata::<NativeRecordCodec>();
    match object.with(|payload| {
        let view = payload.view();
        if view.layout().is_err() {
            return formatter.write_str("<moved>");
        }
        format_view(view, formatter, spec, true, codec.as_deref())
    }) {
        Ok(result) => result,
        Err(_) => write!(formatter, "<{}>", object.descriptor().layout().rils_type()),
    }
}

/// Dispatches on the borrowed storage category; policies belong to declarations.
pub(crate) fn render_registered(
    value: &super::super::Value,
    spec: &FormatSpec,
) -> Result<Option<String>, String> {
    use super::super::{
        borrowed::{Read, native_codec, with_referent},
        native_ops,
    };
    if uses_native_method(spec) && native_ops::has_method(value, native_ops::DISPLAY)? {
        return Ok(None);
    }
    let codec = native_codec(value)?;
    let child = |view: DynamicValueRef<'_>, formatter: &mut Formatter<'_>, spec: &FormatSpec| {
        format_view(view, formatter, spec, true, codec.as_deref())
    };
    let registry = rils_stdlib::native::registry();
    with_referent(value, |value| match value {
        Read::View(view) => registry.render_view(&view, spec, &child),
        Read::Leaf(leaf) => registry.render_leaf(&leaf, spec),
        Read::Host(_) => None,
    })?
    .transpose()
}

fn format_view(
    view: DynamicValueRef<'_>,
    formatter: &mut Formatter<'_>,
    spec: &FormatSpec,
    tuple_trailing_comma: bool,
    codec: Option<&NativeRecordCodec>,
) -> fmt::Result {
    let layout = view.layout().map_err(|_| fmt::Error)?;
    if uses_native_method(spec)
        && let Some(codec) = codec
        && let Some(descriptor) = codec.registered_type(&layout).map_err(|_| fmt::Error)?
        && descriptor.has_method(super::super::native_ops::DISPLAY)
    {
        return format_native_output(
            descriptor.call_view(view.clone(), super::super::native_ops::DISPLAY, &[]),
            layout.rils_type(),
            formatter,
        );
    }
    let child = |view: DynamicValueRef<'_>, formatter: &mut Formatter<'_>, spec: &FormatSpec| {
        format_view(view, formatter, spec, true, codec)
    };
    if let Some(result) =
        rils_stdlib::native::registry().format_view(&view, formatter, spec, &child)
    {
        return result.map_err(|_| fmt::Error)?;
    }
    match layout.rils_type() {
        Type::Unit => formatter.write_str("()"),
        Type::Named { name, .. } if layout.variant_alternatives().is_some() => {
            let index = view.variant_index().map_err(|_| fmt::Error)?;
            let variant = layout.variant_name(index).ok_or(fmt::Error)?;
            let payload = view.variant_payload().map_err(|_| fmt::Error)?;
            let payload_layout = payload.layout().map_err(|_| fmt::Error)?;
            if matches!(payload_layout.rils_type(), Type::Unit) {
                return write!(formatter, "{name}::{variant}");
            }
            if matches!(payload_layout.rils_type(), Type::Named { .. }) {
                return format_view(payload, formatter, spec, true, codec);
            }
            write!(formatter, "{name}::{variant}")?;
            format_view(payload, formatter, spec, false, codec)
        }
        ty if layout.record_fields().is_some() => {
            let fields = layout.record_fields().expect("checked record layout");
            let (prefix, open, close, named) = match ty {
                Type::Named { name, .. } => (name.as_str(), " { ", " }", true),
                Type::Tuple(_) => ("", "(", ")", false),
                Type::Array { .. } => ("", "[", "]", false),
                _ => return write!(formatter, "<{ty}>"),
            };
            formatter.write_str(prefix)?;
            formatter.write_str(open)?;
            for (index, field) in fields.iter().enumerate() {
                if index > 0 {
                    formatter.write_str(", ")?;
                }
                if named {
                    write!(formatter, "{}: ", field.name())?;
                }
                match view.field(index) {
                    Ok(child) => format_view(child, formatter, spec, true, codec)?,
                    Err(_) => formatter.write_str("<moved>")?,
                }
            }
            if tuple_trailing_comma && matches!(ty, Type::Tuple(_)) && fields.len() == 1 {
                formatter.write_str(",")?;
            }
            formatter.write_str(close)
        }
        ty => {
            if layout.is_rust_type::<std::rc::Rc<super::super::ReferenceValue>>() {
                return view
                    .with_rust::<std::rc::Rc<super::super::ReferenceValue>, _>(|reference| {
                        format_reference(reference, formatter, spec)
                    })
                    .map_err(|_| fmt::Error)?;
            }
            write!(formatter, "<{ty}>")
        }
    }
}

fn uses_native_method(spec: &FormatSpec) -> bool {
    spec.kind == FormatKind::Debug || (spec.kind == FormatKind::Display && spec.precision.is_none())
}
