//! Option formatting borrows only its present payload through the caller's visitor.

use rils_syntax::format::{FormatKind, FormatSpec};

pub(super) fn format(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    child: rils_native::FormatChild<'_>,
) -> Result<std::fmt::Result, String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for Option".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for Option".into());
    }
    if !view.option_is_some()? {
        return Ok(formatter.write_str("None"));
    }
    let payload = view.option_item()?;
    let child_spec = FormatSpec {
        kind: spec.kind,
        alternate: spec.alternate,
        ..FormatSpec::default()
    };
    Ok((|| {
        formatter.write_str("Some(")?;
        child(payload, formatter, &child_spec)?;
        formatter.write_str(")")
    })())
}
