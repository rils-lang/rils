//! Native method entry points collected from the shared standard-library definitions.

use crate::Value;
use rils_stdlib_macros::native_call_registry;

mod fallback;

rils_stdlib::stdlib_definitions!(native_call_registry);

pub fn call_symbol(symbol: &str, arguments: &[Value]) -> Option<Result<Value, String>> {
    if let Some((owner, member)) = rils_builtins::native_member_owner(symbol)
        && owner.kind == rils_builtins::BuiltinKind::Trait
        && let Some(receiver) = arguments.first()
        && let Some(method) = crate::value::native_ops::declared_method(
            receiver,
            &format!("{}::{}", owner.path, member.name),
        )
        && let Some(result) = call_declared_symbol(method.native_symbol?, arguments)
    {
        return Some(result);
    }
    // Successful borrowed adapters need no scan of the owned registry.
    // Keep the ownership check before invoking any dynamic descriptor fallback.
    call_declared_symbol(symbol, arguments)
        .or_else(|| fallback::iterator_next_symbol(symbol, arguments))
        .or_else(|| {
            if is_owned_symbol(symbol) {
                return Some(Err(
                    "owned native call requires an owned argument frame".into()
                ));
            }
            match arguments.first()? {
                Value::Native(object) => object.call(symbol, &arguments[1..]),
                _ => None,
            }
        })
}
