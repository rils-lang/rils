//! Explicit declaration-owned handlers for methods needing execution services.
use super::*;
use crate::native_entries::Table;

#[cfg(test)]
#[path = "../../../tests/unit/context_call.rs"]
mod tests;

pub(super) fn handler(method: &ImplItemFn) -> syn::Result<Option<Path>> {
    let markers = method
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("rils_context"))
        .collect::<Vec<_>>();
    match markers.as_slice() {
        [] => Ok(None),
        [marker] => marker.parse_args().map(Some),
        _ => Err(Error::new_spanned(
            method,
            "only one context handler is allowed",
        )),
    }
}

pub(super) fn tokens(definition: &Definition) -> syn::Result<Option<proc_macro2::TokenStream>> {
    let mut arms = Vec::new();

    let module = &definition.path;
    for (method, implementation) in definition
        .methods
        .iter()
        .map(|method| (method, None))
        .chain(
            exported_trait_methods(definition)
                .map(|(method, implementation)| (method, Some(implementation))),
        )
    {
        let Some(handler) = handler(method)? else {
            continue;
        };
        let symbol = symbol(module, method, implementation);
        let arity = method.sig.inputs.len();
        arms.push((symbol.clone(), quote!(if arguments.len() == #arity {
                #handler(context, arguments)
            } else {
                Err(format!("native method `{}` expects {} arguments, found {}", #symbol, #arity, arguments.len()).into())
            })));
    }
    if arms.is_empty() {
        return Ok(None);
    }
    Ok(Some(Table::Context.emit(arms)))
}

pub(super) fn symbol(
    module: &Path,
    method: &ImplItemFn,
    implementation: Option<&ItemImpl>,
) -> String {
    let module = quote!(#module).to_string().replace(' ', "");
    let name = &method.sig.ident;
    match implementation.and_then(|item| item.trait_.as_ref()) {
        Some((_, path, _)) => format!("{module}::{}::{name}", path.segments.last().unwrap().ident),
        None => format!("{module}::{name}"),
    }
}
