//! Existing adapters that need an execution context instead of a generated value bridge.

use std::{collections::HashSet, sync::OnceLock};

use crate::Value;

pub(super) fn formatter_symbol(symbol: &str, arguments: &[Value]) -> Option<Result<Value, String>> {
    let (owner, member) = rils_builtins::native_member_owner(symbol)?;
    let formatter = rils_builtins::builtin("Formatter")?;
    if !std::ptr::eq(owner, formatter) {
        return None;
    }
    Some((|| {
        let [receiver, value] = arguments else {
            return Err(format!(
                "Formatter::{} expects a receiver and one argument",
                member.name
            ));
        };
        match member.name {
            "write_str" => {
                let value = value
                    .get_cloned::<String>()
                    .ok()
                    .ok_or("Formatter::write_str expects string")?;
                crate::formatting::buffer_from_value(receiver)?.write_str(&value);
                crate::formatting::format_ok()
            }
            "write_derived_debug" => {
                Err("Formatter::write_derived_debug requires a formatting context".into())
            }
            _ => Err("unsupported Formatter operation".into()),
        }
    })())
}

pub(super) fn iterator_next_symbol(
    symbol: &str,
    arguments: &[Value],
) -> Option<Result<Value, String>> {
    static NEXT_SYMBOLS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let symbols = NEXT_SYMBOLS.get_or_init(|| {
        let iterator = rils_builtins::builtin("Iterator");
        rils_builtins::BUILTINS
            .iter()
            .flat_map(|declaration| {
                declaration
                    .members
                    .iter()
                    .map(move |member| (declaration, member))
            })
            .filter(|(owner, member)| {
                member.name == "next"
                    && (member.trait_name == Some("Iterator")
                        || iterator.is_some_and(|iterator| owner.path == iterator.path))
            })
            .map(|(_, member)| member)
            .filter_map(|member| member.native_symbol)
            .collect()
    });
    if !symbols.contains(symbol) {
        return None;
    }
    if arguments.len() != 1 {
        return Some(Err(format!(
            "iterator method expects one receiver, found {} arguments",
            arguments.len()
        )));
    }
    Some(super::super::range::next(arguments))
}
