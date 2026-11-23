use super::*;
use rils_execution::value::{
    borrowed_sum::{self, Branch},
    sum,
};

fn parts(pattern: &HirPattern) -> Option<(Branch, Option<&HirPattern>)> {
    let (path, inner) = match pattern {
        HirPattern::TupleVariant { path, fields } if fields.len() == 1 => (path, Some(&fields[0])),
        HirPattern::Path(path) => (path, None),
        _ => return None,
    };
    let (variant, owner) = path.split_last()?;
    let branch = match owner {
        [owner] => sum::declared_branch(owner, variant),
        _ => sum::declared_branch(&owner.join("::"), variant),
    }?;
    (inner.is_none() == (branch == Branch::None)).then_some((branch, inner))
}

pub(super) fn matches(pattern: &HirPattern, value: &Value) -> Option<bool> {
    let (expected, inner) = parts(pattern)?;
    let actual = match sum::branch(value) {
        Ok(Some(branch)) => branch,
        Ok(None) => return None,
        Err(_) => return Some(false),
    };
    Some(
        actual == expected
            && inner.is_none_or(|pattern| {
                sum::borrow_payload(value, actual)
                    .is_ok_and(|child| pattern_matches(pattern, &child))
            }),
    )
}

pub(super) fn collect(
    pattern: &HirPattern,
    value: &Value,
    bindings: &mut Vec<(usize, Value)>,
    borrowed: bool,
) -> Option<Result<(), String>> {
    let (expected, inner) = parts(pattern)?;
    let actual = match sum::branch(value) {
        Ok(Some(branch)) => branch,
        Ok(None) => return None,
        Err(error) => return Some(Err(error)),
    };
    Some((|| {
        if actual != expected {
            return Err("pattern does not match sum branch".into());
        }
        if let Some(pattern) = inner
            && native_record::has_binding(pattern)
        {
            let child = if value.as_reference().is_some() {
                borrowed_sum::bind_payload(value, actual)?
            } else if borrowed {
                sum::borrow_payload(value, actual)?
            } else {
                sum::bind_payload(value, actual)?
            };
            collect_pattern_bindings(pattern, &child, bindings)?;
        }
        Ok(())
    })())
}
