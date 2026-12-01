//! Format argument assembly and text layout shared by all execution backends.

use rils_syntax::format::{FormatAlignment, FormatPiece, FormatSpec, parse_format_string};

/// Render placeholders in order. The callback supplies final text, including width.
pub fn format_arguments_with<T, E: From<String>>(
    format: &str,
    arguments: &[T],
    mut render: impl FnMut(&T, &FormatSpec) -> Result<String, E>,
) -> Result<String, E> {
    let pieces = parse_format_string(format).map_err(|error| E::from(error.message))?;
    let mut output = String::new();
    for piece in pieces {
        match piece {
            FormatPiece::Text(text) => output.push_str(&text),
            FormatPiece::Placeholder { argument, spec } => {
                let value = arguments.get(argument).ok_or_else(|| {
                    format!("format placeholder references missing argument {argument}")
                })?;
                output.push_str(&render(value, &spec)?);
            }
        }
    }
    Ok(output)
}

/// Apply the requested width, alignment and padding to rendered content.
pub fn finish_rendered(rendered: String, spec: &FormatSpec) -> String {
    apply_width(rendered, spec)
}

fn apply_width(rendered: String, spec: &FormatSpec) -> String {
    let Some(width) = spec.width else {
        return rendered;
    };
    let padding = width.saturating_sub(rendered.chars().count());
    if padding == 0 {
        return rendered;
    }
    if spec.zero_pad {
        let sign = usize::from(rendered.starts_with('+') || rendered.starts_with('-'));
        let unsigned = &rendered[sign..];
        let radix = if unsigned.starts_with("0x")
            || unsigned.starts_with("0X")
            || unsigned.starts_with("0b")
            || unsigned.starts_with("0o")
        {
            2
        } else {
            0
        };
        let (head, tail) = rendered.split_at(sign + radix);
        return format!("{head}{}{tail}", "0".repeat(padding));
    }
    let fill = spec.fill.unwrap_or(' ');
    let (left, right) = match spec.alignment {
        FormatAlignment::Left => (0, padding),
        FormatAlignment::Center => (padding / 2, padding - padding / 2),
        FormatAlignment::Right | FormatAlignment::Unspecified => (padding, 0),
    };
    format!(
        "{}{}{}",
        fill.to_string().repeat(left),
        rendered,
        fill.to_string().repeat(right)
    )
}
