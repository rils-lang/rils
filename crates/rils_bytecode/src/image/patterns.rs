use crate::{hir::HirPattern, value::Value};

mod native_enum;
mod native_record;
mod native_sum;

pub(super) fn pattern_locals_valid(pattern: &HirPattern, local_count: usize) -> bool {
    pattern_locals_satisfy(pattern, &|local| local < local_count)
}

pub(super) fn pattern_locals_satisfy(pattern: &HirPattern, valid: &impl Fn(usize) -> bool) -> bool {
    match pattern {
        HirPattern::Binding(local) => valid(*local),
        HirPattern::TupleVariant { fields, .. } => fields
            .iter()
            .all(|pattern| pattern_locals_satisfy(pattern, valid)),
        HirPattern::Record { fields, .. } => fields
            .iter()
            .all(|(_, pattern)| pattern_locals_satisfy(pattern, valid)),
        HirPattern::Wildcard | HirPattern::Literal(_) | HirPattern::Path(_) => true,
    }
}

pub(super) fn pattern_matches(pattern: &HirPattern, value: &Value) -> bool {
    if matches!(pattern, HirPattern::Wildcard | HirPattern::Binding(_)) {
        return true;
    }
    if let Some(matches) = native_sum::matches(pattern, value) {
        return matches;
    }
    if let Some(matches) = native_record::matches(pattern, value) {
        return matches;
    }
    if let Some(matches) = native_enum::matches(pattern, value) {
        return matches;
    }
    match pattern {
        HirPattern::Wildcard | HirPattern::Binding(_) => true,
        HirPattern::Literal(literal) => {
            rils_execution::value::equality::literal_matches(&hir_literal_value(literal), value)
                .unwrap_or(false)
        }
        HirPattern::TupleVariant { .. } | HirPattern::Record { .. } | HirPattern::Path(_) => false,
    }
}

pub(super) fn collect_pattern_bindings(
    pattern: &HirPattern,
    value: &Value,
    bindings: &mut Vec<(usize, Value)>,
) -> Result<(), String> {
    if let Some(result) = native_sum::collect(pattern, value, bindings, false) {
        return result;
    }
    if let Some(result) = native_record::collect(pattern, value, bindings, false) {
        return result;
    }
    if let Some(result) = native_enum::collect(pattern, value, bindings, false) {
        return result;
    }
    match pattern {
        HirPattern::Binding(local) => {
            bindings.push((*local, value.clone()));
        }
        HirPattern::TupleVariant { .. } | HirPattern::Record { .. } => {}
        HirPattern::Wildcard | HirPattern::Literal(_) | HirPattern::Path(_) => {}
    }
    Ok(())
}

use rils_execution::constant_data::scalar_value as hir_literal_value;

fn pattern_variant(path: &[String]) -> Option<(&[String], &str)> {
    let (variant, type_path) = path.split_last()?;
    (!type_path.is_empty()).then_some((type_path, variant.as_str()))
}

fn type_path_matches(canonical: &str, pattern: &[String]) -> bool {
    canonical.split("::").eq(pattern.iter().map(String::as_str))
}
