//! Vec owns its native formatting policy; children use the caller's visitor.

use rils_syntax::format::{FormatKind, FormatSpec};

pub(super) fn format(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    child: rils_native::FormatChild<'_>,
) -> Result<std::fmt::Result, String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for Vec".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for Vec".into());
    }
    // Validate and project under the original owner, without cloning any item.
    let length = view.sequence_len()?;
    let child_spec = FormatSpec {
        kind: spec.kind,
        alternate: spec.alternate,
        ..FormatSpec::default()
    };
    let mut render = || {
        formatter.write_str("[")?;
        for index in 0..length {
            if index > 0 {
                formatter.write_str(", ")?;
            }
            child(
                view.sequence_item(index).map_err(|_| std::fmt::Error)?,
                formatter,
                &child_spec,
            )?;
        }
        formatter.write_str("]")
    };
    Ok(render())
}
