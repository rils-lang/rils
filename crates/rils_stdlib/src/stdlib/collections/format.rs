//! Shared Debug view formatters for native collections nested inside structural views.

use std::fmt;

use rils_syntax::format::{FormatKind, FormatSpec};
use rils_value::{DynamicPathStep, DynamicValueRef};

struct ViewChild<'a> {
    view: DynamicValueRef<'a>,
    child: rils_native::FormatChild<'a>,
    spec: FormatSpec,
}

impl fmt::Debug for ViewChild<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        (self.child)(self.view.clone(), formatter, &self.spec)
    }
}

fn collection_child_spec(spec: &FormatSpec) -> Result<FormatSpec, String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for this collection".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for this collection".into());
    }
    Ok(FormatSpec {
        kind: spec.kind,
        alternate: spec.alternate,
        ..FormatSpec::default()
    })
}

pub(super) fn format_map_view(
    view: &DynamicValueRef<'_>,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
    child: rils_native::FormatChild<'_>,
) -> Result<fmt::Result, String> {
    let child_spec = collection_child_spec(spec)?;
    let length = view.sequence_len()?;
    let mut entries = Vec::with_capacity(length);
    for index in 0..length {
        let entry = view.sequence_item(index)?;
        let key = entry.project(DynamicPathStep::Field(0))?;
        let value = entry.project(DynamicPathStep::Field(1))?;
        entries.push((key, value));
    }
    let mut map = formatter.debug_map();
    for (key, value) in entries {
        map.entry(
            &ViewChild {
                view: key,
                child,
                spec: child_spec.clone(),
            },
            &ViewChild {
                view: value,
                child,
                spec: child_spec.clone(),
            },
        );
    }
    Ok(map.finish())
}

pub(super) fn format_set_view(
    view: &DynamicValueRef<'_>,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
    child: rils_native::FormatChild<'_>,
) -> Result<fmt::Result, String> {
    let child_spec = collection_child_spec(spec)?;
    let length = view.sequence_len()?;
    let mut items = Vec::with_capacity(length);
    for index in 0..length {
        items.push(view.sequence_item(index)?);
    }
    let mut set = formatter.debug_set();
    for item in items {
        set.entry(&ViewChild {
            view: item,
            child,
            spec: child_spec.clone(),
        });
    }
    Ok(set.finish())
}

pub(super) fn format_list_view(
    view: &DynamicValueRef<'_>,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
    child: rils_native::FormatChild<'_>,
) -> Result<fmt::Result, String> {
    let child_spec = collection_child_spec(spec)?;
    let length = view.sequence_len()?;
    let mut items = Vec::with_capacity(length);
    for index in 0..length {
        items.push(view.sequence_item(index)?);
    }
    let mut list = formatter.debug_list();
    for item in items {
        list.entry(&ViewChild {
            view: item,
            child,
            spec: child_spec.clone(),
        });
    }
    Ok(list.finish())
}
