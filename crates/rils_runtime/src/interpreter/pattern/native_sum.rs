use super::*;
use rils_execution::value::{borrowed_sum, sum};

pub(super) fn matches(
    pattern: &Pattern,
    value: &Value,
    bindings: &mut Vec<(String, Value)>,
    environment: &EnvironmentRef,
    borrowed: bool,
) -> Option<bool> {
    let (path, inner) = match pattern {
        Pattern::TupleVariant { path, fields, .. } if fields.len() == 1 => {
            (path.as_slice(), Some(&fields[0]))
        }
        Pattern::Path { path, .. } => (path.as_slice(), None),
        Pattern::Binding { name, .. } => (std::slice::from_ref(name), None),
        _ => return None,
    };
    let constructor = variant_constructor(path, environment, pattern.span())?;
    let expected = sum::declared_branch(&constructor.type_definition.name, &constructor.variant)?;
    let actual = match sum::branch(value) {
        Ok(Some(branch)) => branch,
        Ok(None) => return None,
        Err(_) => return Some(false),
    };
    Some((|| {
        if actual != expected {
            return false;
        }
        let Some(pattern) = inner else { return true };
        let Ok(child) = sum::borrow_payload(value, actual) else {
            return false;
        };
        let mut probes = Vec::new();
        if !pattern_matches(pattern, &child, &mut probes, environment) {
            return false;
        }
        if borrowed || value.as_reference().is_some() {
            drop(probes);
            drop(child);
            if !native_record::has_binding(pattern, environment) {
                return true;
            }
            let child = if value.as_reference().is_some() {
                borrowed_sum::bind_payload(value, actual)
            } else {
                sum::borrow_payload(value, actual)
            };
            return child
                .is_ok_and(|child| pattern_matches(pattern, &child, bindings, environment));
        }
        drop(probes);
        drop(child);
        if !native_record::has_binding(pattern, environment) {
            return true;
        }
        sum::bind_payload(value, actual)
            .is_ok_and(|child| pattern_matches(pattern, &child, bindings, environment))
    })())
}
