//! Existing adapters that need an execution context instead of a generated value bridge.

use std::{collections::HashSet, sync::OnceLock};

use crate::Value;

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
    Some(super::super::indexed_iter::next(arguments))
}
