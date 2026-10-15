//! Result formatting borrows only the active alternative through the caller's visitor.

use rils_syntax::format::{FormatKind, FormatSpec};

pub(super) fn format(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    child: rils_native::FormatChild<'_>,
) -> Result<std::fmt::Result, String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for Result".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for Result".into());
    }
    let prefix = match view.variant_index()? {
        0 => "Ok(",
        1 => "Err(",
        _ => return Err("invalid Result alternative".into()),
    };
    let payload = view.variant_payload()?;
    let child_spec = FormatSpec {
        kind: spec.kind,
        alternate: spec.alternate,
        ..FormatSpec::default()
    };
    Ok((|| {
        formatter.write_str(prefix)?;
        child(payload, formatter, &child_spec)?;
        formatter.write_str(")")
    })())
}
