//! Calls into a single-value storage wrapper, selected only by declared signatures.
use super::*;
use proc_macro2::TokenStream as Tokens;

mod signature;
use signature::{Output, Signature};

pub(super) fn tokens(definition: &Definition) -> syn::Result<Option<Tokens>> {
    let Some(wrapper) = slot::wrapper(&definition.item)? else {
        return Ok(None);
    };
    let rust = slot::erased_type(&wrapper);
    let parameters = storage::language_parameters(&definition.item)?;
    let parameter = &parameters[0];
    let module = &definition.path;
    let mut borrowed = Vec::new();
    let mut owned = Vec::new();
    let mut owned_symbols = Vec::new();
    let mut constructors = Vec::new();
    let mut constructor_symbols = Vec::new();
    for method in &definition.methods {
        let signature = Signature::parse(method, parameter)?;
        let name = &method.sig.ident;
        let symbol = format!("{}::{name}", quote!(#module).to_string().replace(' ', ""));
        let arity = method.sig.inputs.len();
        let checked = |body: Tokens| {
            quote! {
                #symbol => Some(if arguments.len() == #arity { (|| { #body })() }
                    else { Err(format!("native method `{}` expects {} arguments, found {}", #symbol, #arity, arguments.len())) }),
            }
        };
        let finish = match signature.output {
            Output::Reference(mutable) => quote!(call.finish_projection(result, #mutable)),
            Output::SelfType => quote! {
                let result = call.opaque(result, &call.result_type())?;
                call.finish(result)
            },
            Output::Element => quote!(call.finish(result)),
            Output::Unit => quote! {
                let (): () = result;
                call.fresh_result_context();
                let result = call.scalar((), &call.result_type())?;
                call.finish(result)
            },
        };
        let fallible = signature.fallible.then(|| quote!(?));
        if !signature.has_input {
            borrowed.push(checked(quote! {
                let call = crate::runtime_builtins::opaque::Call::borrowed::<#rust>(symbol, &arguments[0])?;
                let result = call.shared::<#rust, _>(|receiver| receiver.#name())?#fallible;
                #finish
            }));
            continue;
        }
        let has_receiver = signature.shared;
        let finish_update = signature
            .fallible
            .then(|| quote!(let result = result.finish();));
        let call = if has_receiver {
            quote! {
                let result = call.shared::<#rust, _>(|receiver| receiver.#name(value))?#fallible;
                call.commit_receiver_context()?;
                #finish_update
            }
        } else {
            quote!(let result = <#rust>::#name(value)#fallible;)
        };
        let body = quote! {
            let mut call = crate::runtime_builtins::opaque::Call::owned::<#rust>(symbol, &arguments, context, expected, #has_receiver)?;
            let value = call.argument(arguments.pop().expect("arity checked"), 0)?;
            #call
            #finish
        };
        owned_symbols.push(symbol.clone());
        owned.push(checked(body.clone()));
        borrowed.push(checked(quote! {
            Err("owned native call requires an owned argument frame".into())
        }));
        if !has_receiver {
            constructor_symbols.push(symbol.clone());
            constructors.push(checked(body));
        }
    }
    let owned_dispatch = (!owned_symbols.is_empty()).then(|| quote! {
        pub fn is_owned_symbol(symbol: &str) -> bool { [#(#owned_symbols),*].contains(&symbol) }
        pub fn call_owned_symbol(symbol: &str, mut arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext) -> Option<Result<crate::Value, String>> {
            let expected = None;
            match symbol { #(#owned)* _ => None }
        }
    });
    let constructor_dispatch = (!constructor_symbols.is_empty()).then(|| quote! {
        pub fn is_constructor_symbol(symbol: &str) -> bool { [#(#constructor_symbols),*].contains(&symbol) }
        pub fn call_constructor_symbol(symbol: &str, mut arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>) -> Option<Result<crate::Value, String>> {
            match symbol { #(#constructors)* _ => None }
        }
    });
    Ok(Some(quote! {
        pub fn call_symbol(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
            match symbol { #(#borrowed)* _ => { let _ = arguments; None } }
        }
        #owned_dispatch
        #constructor_dispatch
    }))
}

#[cfg(test)]
#[path = "../../../tests/unit/slot_storage.rs"]
mod tests;
