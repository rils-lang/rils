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
    if let Some((start, end)) = reference.slice_window() {
        return match reference.with_borrowed_target(|value| match value {
            Read::View(view) => {
                format_slice_window(view, start, end, formatter, spec, codec.as_deref())
            }
            _ => formatter.write_str("<invalid slice>"),
        }) {
            Ok(result) => result,
            Err(_) => formatter.write_str("<invalid reference>"),
        };
    }
    match reference.with_borrowed_target(|value| match value {
        Read::View(view) => format_view(view, formatter, spec, codec.as_deref()),
        Read::Str(text) => format_str(text, formatter, spec),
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
        format_view(view, formatter, spec, codec.as_deref())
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
    if let Some(reference) = value.as_reference()
        && let Ok(target) = reference.projection_referent()
        && let Some((start, end)) = target.slice_window()
    {
        return render_slice_window(&target, start, end, spec, codec.as_deref()).map(Some);
    }
    let child = |view: DynamicValueRef<'_>, formatter: &mut Formatter<'_>, spec: &FormatSpec| {
        format_view(view, formatter, spec, codec.as_deref())
    };
    let registry = rils_stdlib::native::registry();
    with_referent(value, |value| match value {
        Read::View(view) => registry.render_view(&view, spec, &child),
        Read::Leaf(leaf) => registry.render_leaf(&leaf, spec),
        Read::Str(text) => Some(render_str(text, spec)),
        Read::Host(_) => None,
    })?
    .transpose()
}

fn format_str(text: &str, formatter: &mut Formatter<'_>, spec: &FormatSpec) -> fmt::Result {
    let owned = text.to_owned();
    <rils_stdlib::stdlib::string::format::NativeFormat as rils_native::LeafFormatPolicy<String>>::format(
        &owned, formatter, spec,
    )
    .unwrap_or(Err(fmt::Error))
}

fn render_str(text: &str, spec: &FormatSpec) -> Result<String, String> {
    let owned = text.to_owned();
    let mut rendered = String::new();
    struct Adapter<'a>(
        &'a String,
        &'a FormatSpec,
        std::cell::RefCell<Option<String>>,
    );
    impl fmt::Display for Adapter<'_> {
        fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
            match <rils_stdlib::stdlib::string::format::NativeFormat as rils_native::LeafFormatPolicy<String>>::format(
                self.0, formatter, self.1,
            ) {
                Ok(result) => result,
                Err(error) => {
                    *self.2.borrow_mut() = Some(error);
                    Err(fmt::Error)
                }
            }
        }
    }
    let adapter = Adapter(&owned, spec, std::cell::RefCell::new(None));
    use std::fmt::Write as _;
    if write!(&mut rendered, "{adapter}").is_err() {
        if let Some(error) = adapter.2.into_inner() {
            return Err(error);
        }
        return Err("failed to format str".into());
    }
    Ok(rils_stdlib::stdlib::fmt::finish_rendered(rendered, spec))
}

fn format_view(
    view: DynamicValueRef<'_>,
    formatter: &mut Formatter<'_>,
    spec: &FormatSpec,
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
        format_view(view, formatter, spec, codec)
    };
    if let Some(result) =
        rils_stdlib::native::registry().format_view(&view, formatter, spec, &child)
    {
        return result.map_err(|_| fmt::Error)?;
    }
    if layout.is_rust_type::<std::rc::Rc<super::super::ReferenceValue>>() {
        return view
            .with_rust::<std::rc::Rc<super::super::ReferenceValue>, _>(|reference| {
                format_reference(reference, formatter, spec)
            })
            .map_err(|_| fmt::Error)?;
    }
    write!(formatter, "<{}>", layout.rils_type())
}

fn format_slice_window(
    view: DynamicValueRef<'_>,
    start: usize,
    end: usize,
    formatter: &mut Formatter<'_>,
    spec: &FormatSpec,
    codec: Option<&NativeRecordCodec>,
) -> fmt::Result {
    let indexed = view.indexed().map_err(|_| fmt::Error)?;
    let child_spec = FormatSpec {
        kind: spec.kind,
        alternate: spec.alternate,
        ..FormatSpec::default()
    };
    formatter.write_str("[")?;
    for (offset, index) in (start..end).enumerate() {
        if offset > 0 {
            formatter.write_str(", ")?;
        }
        match indexed.item(index) {
            Ok(item) => format_view(item, formatter, &child_spec, codec)?,
            Err(_) => formatter.write_str("<moved>")?,
        }
    }
    formatter.write_str("]")
}

fn render_slice_window(
    reference: &super::super::ReferenceValue,
    start: usize,
    end: usize,
    spec: &FormatSpec,
    codec: Option<&NativeRecordCodec>,
) -> Result<String, String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for a slice".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for a slice".into());
    }
    struct Adapter<'a>(
        &'a super::super::ReferenceValue,
        usize,
        usize,
        &'a FormatSpec,
        Option<&'a NativeRecordCodec>,
    );
    impl fmt::Display for Adapter<'_> {
        fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
            self.0
                .with_borrowed_target(|value| match value {
                    super::super::borrowed::Read::View(view) => {
                        format_slice_window(view, self.1, self.2, formatter, self.3, self.4)
                    }
                    _ => Err(fmt::Error),
                })
                .map_err(|_| fmt::Error)?
        }
    }
    let mut rendered = String::new();
    use std::fmt::Write as _;
    write!(
        &mut rendered,
        "{}",
        Adapter(reference, start, end, spec, codec)
    )
    .map_err(|_| "failed to format slice".to_owned())?;
    Ok(rils_stdlib::stdlib::fmt::finish_rendered(rendered, spec))
}

fn uses_native_method(spec: &FormatSpec) -> bool {
    spec.kind == FormatKind::Debug || (spec.kind == FormatKind::Display && spec.precision.is_none())
}
