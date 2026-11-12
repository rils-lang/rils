//! Shared receivers expose real borrowed fields to the original method body.
use quote::{format_ident, quote};
use syn::{ImplItemFn, ReturnType};

use super::super::{Definition, Tokens};

pub(super) fn call(definition: &Definition, method: &ImplItemFn) -> syn::Result<Tokens> {
    let owned = super::types::alias_use(
        definition,
        None,
        &format_ident!("Owned"),
        &syn::parse_quote!(Self),
    );
    let output_ty = match &method.sig.output {
        ReturnType::Default => syn::parse_quote!(()),
        ReturnType::Type(_, ty) => *ty.clone(),
    };
    let output = super::types::alias_use(
        definition,
        Some(method),
        &format_ident!("Output"),
        &output_ty,
    );
    let fallible = super::fallible::method(method).is_some();
    let name = if fallible {
        format_ident!("__rils_try_{}", method.sig.ident)
    } else {
        method.sig.ident.clone()
    };
    let invocation = if fallible {
        quote!(native_self.#name())
    } else {
        quote!(Ok::<_, String>(native_self.#name()))
    };
    Ok(quote! {
        let context = crate::runtime_builtins::NativeOwnedContext::default();
        let call = super::super::enum_call::Call::prepare(symbol, arguments, &context, None)?;
        let receiver_plan = call.plan::<#owned>(call.receiver_type())?;
        let output_plan = call.plan::<#output>(call.result_type())?;
        let result = call.with_shared(&arguments[0], |view| {
            let native_self = <#owned as ::rils_stdlib::native::bridge::BoundBorrow>::borrow(&receiver_plan, view)?;
            #invocation
        })?;
        call.encode_with(result, &output_plan)
    })
}
