//! Formatting methods supplied by the standard library through generic execution services.
use super::{Formatter, FormatterBuffer};
use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::{
    Type,
    format::{FormatKind, FormatSpec},
};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue, DynamicValueRef};
use std::{fmt, rc::Rc};

pub fn write_str<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, value] = arguments else {
        return Err("native method expects two arguments".to_owned().into());
    };
    let text = context.read(value, read_text)?;
    context.with_mut::<Formatter, _>(receiver, |formatter| formatter.write_str(&text))?;
    success(context)
}

pub fn write_derived_debug<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, value] = arguments else {
        return Err("native method expects two arguments".to_owned().into());
    };
    // Release the Rust mutable access before any script callback can re-enter.
    let buffer = context.with_mut::<Formatter, _>(receiver, |formatter| formatter.buffer())?;
    let (name, variant, payload_layout) = context.read(value, |read| {
        let NativeRead::View(view) = read else {
            return Err("derived Debug requires a structural value".into());
        };
        let layout = view.layout()?;
        let Type::Named { name, .. } = layout.rils_type() else {
            return Err("derived Debug requires a named type".into());
        };
        if layout.is_variant() {
            let index = view.variant_index()?;
            let variant = layout
                .variant_name(index)
                .ok_or("variant has no declared name")?;
            Ok((
                format!("{name}::{variant}"),
                Some(index),
                view.variant_payload()?.layout()?,
            ))
        } else {
            Ok((name.clone(), None, layout))
        }
    })?;
    if variant.is_some() && payload_layout.rils_type() == &Type::Unit {
        buffer.write_str(&name);
        return success(context);
    }
    let payload = variant
        .map(|index| context.project(value, DynamicPathStep::Variant(index)))
        .transpose()?;
    let parent = payload.as_ref().unwrap_or(value);
    let fields = payload_layout
        .record_fields()
        .ok_or_else(|| C::Error::from("derived Debug requires record fields".to_owned()))?;
    let values = fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            context
                .project(parent, DynamicPathStep::Field(index))
                .map(|value| (field.name(), value))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if variant.is_some() && matches!(payload_layout.rils_type(), Type::Tuple(_)) {
        buffer.write_debug_tuple(&name, values.iter().map(|(_, value)| value), |value| {
            write_child(context, &buffer, value)
        })?;
    } else {
        buffer.write_debug_record(
            &name,
            values.iter().map(|(name, value)| (*name, value)),
            |value| write_child(context, &buffer, value),
        )?;
    }
    success(context)
}

fn success<C: NativeCallContext>(context: &C) -> Result<C::Value, C::Error> {
    let ty = Type::Result(Box::new(Type::Unit), Box::new(Type::named("FormatError")));
    let layout = context.layout(&ty)?;
    let unit = DynamicValue::from_rust(
        layout.variant_alternatives().expect("Result layout")[0].clone(),
        (),
    )?;
    context.publish(DynamicValue::variant(layout, 0, unit)?)
}

fn write_child<C: NativeCallContext>(
    context: &mut C,
    buffer: &Rc<FormatterBuffer>,
    value: &C::Value,
) -> Result<(), C::Error> {
    if invoke(context, buffer, value, "Debug")? {
        return Ok(());
    }
    if try_format_native_collection(context, buffer, value)? {
        return Ok(());
    }
    write_native_child(context, buffer, value)
}

pub fn debug_fmt<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, formatter] = arguments else {
        return Err("Debug::fmt expects two arguments".to_owned().into());
    };
    let buffer = context.with_mut::<Formatter, _>(formatter, |formatter| formatter.buffer())?;
    write_child(context, &buffer, receiver)?;
    success(context)
}

fn try_format_native_collection<C: NativeCallContext>(
    context: &mut C,
    buffer: &Rc<FormatterBuffer>,
    value: &C::Value,
) -> Result<bool, C::Error> {
    enum CollectionDebugKind {
        Map,
        Set,
        List,
    }
    let kind = context.read(value, |read| {
        let NativeRead::View(view) = read else {
            return Ok(None);
        };
        let layout = view.layout()?;
        if !layout.is_sequence() {
            return Ok(None);
        }
        Ok(match layout.rils_type() {
            Type::Named { name, arguments }
                if (name == "HashMap" || name == "BTreeMap") && arguments.len() == 2 =>
            {
                Some(CollectionDebugKind::Map)
            }
            Type::Named { name, arguments }
                if (name == "HashSet" || name == "BTreeSet") && arguments.len() == 1 =>
            {
                Some(CollectionDebugKind::Set)
            }
            Type::Named { name, arguments } if name == "BinaryHeap" && arguments.len() == 1 => {
                Some(CollectionDebugKind::List)
            }
            _ => None,
        })
    })?;
    match kind {
        Some(CollectionDebugKind::Map) => {
            write_collection_map(context, buffer, value)?;
            Ok(true)
        }
        Some(CollectionDebugKind::Set) => {
            write_collection_set(context, buffer, value)?;
            Ok(true)
        }
        Some(CollectionDebugKind::List) => {
            write_collection_list(context, buffer, value)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

fn sequence_len_and_lease<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
) -> Result<(usize, rils_value::SequenceIteratorLease), C::Error> {
    context.read(value, |read| {
        let NativeRead::View(view) = read else {
            return Err("collection Debug requires native sequence storage".into());
        };
        let lease = view.sequence_borrows()?.begin_iteration()?;
        Ok((view.sequence_len()?, lease))
    })
}

fn write_collection_map<C: NativeCallContext>(
    context: &mut C,
    buffer: &Rc<FormatterBuffer>,
    receiver: &C::Value,
) -> Result<(), C::Error> {
    let (len, _lease) = sequence_len_and_lease(context, receiver)?;
    buffer.write_debug_map(0..len, |index, write_sep| {
        let entry = context.project(receiver, DynamicPathStep::Index(index))?;
        let key = context.project(&entry, DynamicPathStep::Field(0))?;
        let value = context.project(&entry, DynamicPathStep::Field(1))?;
        write_child(context, buffer, &key)?;
        write_sep(": ");
        write_child(context, buffer, &value)
    })
}

fn write_collection_set<C: NativeCallContext>(
    context: &mut C,
    buffer: &Rc<FormatterBuffer>,
    receiver: &C::Value,
) -> Result<(), C::Error> {
    let (len, _lease) = sequence_len_and_lease(context, receiver)?;
    buffer.write_debug_set(0..len, |index| {
        let item = context.project(receiver, DynamicPathStep::Index(index))?;
        write_child(context, buffer, &item)
    })
}

fn write_collection_list<C: NativeCallContext>(
    context: &mut C,
    buffer: &Rc<FormatterBuffer>,
    receiver: &C::Value,
) -> Result<(), C::Error> {
    let (len, _lease) = sequence_len_and_lease(context, receiver)?;
    buffer.write_debug_list(0..len, |index| {
        let item = context.project(receiver, DynamicPathStep::Index(index))?;
        write_child(context, buffer, &item)
    })
}

pub fn format_script<C: NativeCallContext>(
    context: &mut C,
    value: &C::Value,
    spec: &FormatSpec,
) -> Result<Option<String>, C::Error> {
    let Some(trait_name) = super::capabilities::trait_name(spec.kind) else {
        return Ok(None);
    };
    let buffer = Rc::new(FormatterBuffer::new(spec.alternate));
    if invoke(context, &buffer, value, trait_name)? {
        return Ok(Some(super::finish_rendered(buffer.finish(), spec)));
    }
    if spec.kind == FormatKind::Debug && try_format_native_collection(context, &buffer, value)? {
        return Ok(Some(super::finish_rendered(buffer.finish(), spec)));
    }
    Ok(None)
}

pub fn native_formatter(buffer: Rc<FormatterBuffer>) -> Result<DynamicValue, String> {
    DynamicValue::from_rust(
        DynamicLayout::of::<Formatter>(Type::named("Formatter")),
        Formatter::from_buffer(buffer),
    )
}

fn invoke<C: NativeCallContext>(
    context: &mut C,
    buffer: &Rc<FormatterBuffer>,
    value: &C::Value,
    trait_name: &str,
) -> Result<bool, C::Error> {
    let formatter = context.publish(native_formatter(buffer.clone())?)?;
    let formatter = context.reference(formatter, true)?;
    if let Some(result) =
        context.invoke_trait(value, &Type::named(trait_name), "fmt", vec![formatter])?
    {
        context.read(&result, |read| {
            let NativeRead::View(view) = read else {
                return Err("format method must return Result<(), FormatError>".into());
            };
            if view.layout()?.rils_type()
                != &Type::Result(Box::new(Type::Unit), Box::new(Type::named("FormatError")))
            {
                return Err("format method must return Result<(), FormatError>".into());
            }
            if view.variant_index()? == 0 {
                Ok(())
            } else {
                Err("formatting failed: <FormatError>".into())
            }
        })?;
        return Ok(true);
    }
    Ok(false)
}

fn write_native_child<C: NativeCallContext>(
    context: &mut C,
    buffer: &Rc<FormatterBuffer>,
    value: &C::Value,
) -> Result<(), C::Error> {
    if let Some((start, end)) = context.slice_window(value)? {
        let is_array = context.read(value, |read| match read {
            NativeRead::View(view) => Ok(matches!(view.layout()?.rils_type(), Type::Array { .. })),
            _ => Err("slice formatting requires indexed storage".into()),
        })?;
        return buffer.write_debug_list(start..end, |index| {
            let step = if is_array {
                DynamicPathStep::Field(index)
            } else {
                DynamicPathStep::Index(index)
            };
            let item = context.project(value, step)?;
            write_child(context, buffer, &item)
        });
    }
    if let Some(output) = context.invoke_native(value, "Display::fmt", &[])? {
        let text = context.read(&output, read_text)?;
        buffer.write_str(&text);
        return Ok(());
    }
    let spec = FormatSpec {
        kind: FormatKind::Debug,
        alternate: buffer.alternate(),
        ..FormatSpec::default()
    };
    let rendered = context.read(value, |read| {
        let registry = crate::native::registry();
        match read {
            NativeRead::View(view) => registry
                .render_view(&view, &spec, &|view, formatter, spec| {
                    format_child(context, view, formatter, spec)
                })
                .unwrap_or_else(|| Ok(format!("<{}>", view.layout()?.rils_type()))),
            NativeRead::Leaf(leaf) => registry
                .render_leaf(&leaf, &spec)
                .unwrap_or_else(|| Ok(format!("<{}>", leaf.rils_type()))),
            NativeRead::Str(text) => render_str(text, &spec),
            NativeRead::Host(ty) => Ok(format!("<{ty}>")),
        }
    })?;
    buffer.write_str(&rendered);
    Ok(())
}

fn format_child<C: NativeCallContext>(
    context: &C,
    view: DynamicValueRef<'_>,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
) -> fmt::Result {
    if let Some(output) = context
        .invoke_native_view(view.clone(), "Display::fmt", &[])
        .map_err(|_| fmt::Error)?
    {
        let text = context.read(&output, read_text).map_err(|_| fmt::Error)?;
        return formatter.write_str(&text);
    }
    context
        .read_view(view, |read| {
            let registry = crate::native::registry();
            let child =
                |view: DynamicValueRef<'_>,
                 formatter: &mut fmt::Formatter<'_>,
                 spec: &FormatSpec| format_child(context, view, formatter, spec);
            Ok(match read {
                NativeRead::View(view) => {
                    match registry.format_view(&view, formatter, spec, &child) {
                        Some(result) => result?,
                        None => write!(formatter, "<{}>", view.layout()?.rils_type()),
                    }
                }
                NativeRead::Leaf(leaf) => match registry.format_leaf(&leaf, formatter, spec) {
                    Some(result) => result?,
                    None => write!(formatter, "<{}>", leaf.rils_type()),
                },
                NativeRead::Str(text) => format_str(text, formatter, spec)?,
                NativeRead::Host(ty) => write!(formatter, "<{ty}>"),
            })
        })
        .map_err(|_| fmt::Error)?
}

fn format_str(
    text: &str,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
) -> Result<fmt::Result, String> {
    let owned = text.to_owned();
    <crate::stdlib::string::format::NativeFormat as rils_native::LeafFormatPolicy<String>>::format(
        &owned, formatter, spec,
    )
}

fn render_str(text: &str, spec: &FormatSpec) -> Result<String, String> {
    struct Adapter<'a>(&'a str, &'a FormatSpec);
    impl fmt::Display for Adapter<'_> {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            format_str(self.0, formatter, self.1).unwrap_or(Err(fmt::Error))
        }
    }
    let rendered = Adapter(text, spec).to_string();
    Ok(super::finish_rendered(rendered, spec))
}

fn read_text(value: NativeRead<'_>) -> Result<String, String> {
    crate::stdlib::str_slice::context::with_text(&value, str::to_owned)
}
