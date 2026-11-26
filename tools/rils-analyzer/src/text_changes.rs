//! Apply one didChange transaction. Each range refers to the preceding edit.
use super::*;

pub(super) fn apply(current: Option<&str>, changes: &[Value]) -> Result<Option<String>, AnyError> {
    let mut edited = None;
    for change in changes {
        let replacement = change
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid_data("missing change text"))?;
        if let Some(range) = change.get("range") {
            if edited.is_none() {
                edited = Some(
                    current
                        .ok_or_else(|| invalid_data("ranged edit without document text"))?
                        .to_owned(),
                );
            }
            let text = edited.as_mut().unwrap();
            let start = edit_offset(text, &range["start"])?;
            let end = edit_offset(text, &range["end"])?;
            if start > end {
                return Err(invalid_data("reversed edit range"));
            }
            text.replace_range(start..end, replacement);
        } else {
            edited = Some(replacement.to_owned());
        }
    }
    Ok(edited)
}

fn edit_offset(text: &str, position: &Value) -> Result<usize, AnyError> {
    let line = u32_at(position, &["line"])?;
    let column = u32_at(position, &["character"])? as usize;
    let mut rest = text;
    for _ in 0..line {
        let Some(end) = rest.find(['\r', '\n']) else {
            return Ok(text.len());
        };
        rest = &rest[end..];
        rest = &rest[if rest.starts_with("\r\n") { 2 } else { 1 }..];
    }
    let start = text.len() - rest.len();
    let line = &rest[..rest.find(['\r', '\n']).unwrap_or(rest.len())];
    let mut units = 0;
    for (byte, c) in line.char_indices() {
        if units == column {
            return Ok(start + byte);
        }
        units += c.len_utf16();
        if units > column {
            return Err(invalid_data("edit range splits a UTF-16 surrogate pair"));
        }
    }
    Ok(start + line.len())
}
