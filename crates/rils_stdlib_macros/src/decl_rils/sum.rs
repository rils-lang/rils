//! Generate sum bridges from receiver and argument signatures.

use crate::native_entries::Table;
use quote::quote;
use syn::{Error, ImplItemFn, ItemEnum};

use super::{Definition, Tokens};

mod bound;
mod callback;
pub(super) mod contracts;
pub(super) mod factory;
pub(crate) mod fallible;
mod owned;
mod query;
mod types;

pub(super) fn declaration_helpers(definition: &Definition) -> syn::Result<Tokens> {
    let aliases = types::aliases(definition)?;
    let implementation = bound::implementation(definition)?;
    Ok(quote!(#aliases #implementation))
}

pub(super) fn helper_name(item: &ItemEnum) -> syn::Ident {
    types::module_name(item)
}

pub(super) fn supports_direct_bridge(item: &ItemEnum, method: &ImplItemFn) -> bool {
    uses_sum_adapter(item, method) || shared_query(item, method)
}

pub(super) fn uses_sum_adapter(item: &ItemEnum, method: &ImplItemFn) -> bool {
    (owned::supports(item, method) && !shared_query(item, method))
        || callback::supports(item, method)
}

fn shared_query(item: &ItemEnum, method: &ImplItemFn) -> bool {
    method.sig.inputs.len() == 1
        && method
            .sig
            .receiver()
            .is_some_and(|receiver| receiver.reference.is_some() && receiver.mutability.is_none())
        && owned::supports(item, method)
}

pub(super) fn native_tokens(definition: &Definition) -> syn::Result<Tokens> {
    let mut callbacks = Vec::new();

    let mut queries = Vec::new();
    let mut owned_calls = Vec::new();

    for method in &definition.methods {
        let name = &method.sig.ident;
        let module = &definition.module;
        let symbol = format!("{}::{name}", quote!(#module).to_string().replace(' ', ""));
        let site = crate::native_entries::member_site(&symbol);
        if callback::supports(&definition.item, method) {
            let call = callback::call(definition, method)?;
            callbacks.push((symbol.clone(), quote!({ let site = #site; #call })));
            queries.push((
                symbol.clone(),
                quote!(Err("native callback context is unavailable".into())),
            ));
        } else if shared_query(&definition.item, method) {
            let call = query::call(definition, method)?;
            queries.push((symbol.clone(), quote!({ let site = #site; #call })));
        } else if uses_sum_adapter(&definition.item, method) {
            let call = owned::call(definition, method)?;
            let arity = method.sig.inputs.len();
            owned_calls.push((symbol.clone(), quote!({ let site = #site; #call })));
            queries.push((
                symbol.clone(),
                quote!(Err(if arguments.len() == #arity {
                    "owned native call requires an owned argument frame".into()
                } else {
                    format!("native method expects {} arguments, found {}", #arity, arguments.len())
                })),
            ));
        } else {
            return Err(Error::new_spanned(
                &method.sig,
                "exported method signature has no native conversion",
            ));
        }
    }
    let factories = factory::native_tokens(definition);
    let queries = Table::Borrowed.emit(queries);
    let owned = Table::Owned.emit(owned_calls);
    let callbacks = Table::Callback.emit(callbacks);
    Ok(quote!(#factories #queries #owned #callbacks))
}
