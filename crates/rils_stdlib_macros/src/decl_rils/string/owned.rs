//! Consuming string methods use owned argument frames, without payload clones.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, FnArg, Type};

use super::definition::Definition;

pub(super) fn tokens(definition: &Definition) -> syn::Result<TokenStream> {
    let mut symbols = Vec::new();
    let mut calls = Vec::new();
    for method in definition
        .methods()
        .filter(|method| method.requires_owned_frame())
    {
        let symbol = method.symbol();
        let arity = method.item.sig.inputs.len();
        let shared = method
            .item
            .sig
            .receiver()
            .is_some_and(|receiver| receiver.reference.is_some());
        let inputs = method.item.sig.inputs.iter().skip(usize::from(shared)).map(|input| {
            let ty = match input {
                FnArg::Receiver(_) => syn::parse_quote!(Self),
                FnArg::Typed(parameter) => *parameter.ty.clone(),
            };
            match &ty {
                Type::Path(path) if path.path.is_ident("Self") || path.path.is_ident("String") => Ok(quote! {
                    crate::runtime_builtins::input::owned::<rils_stdlib::stdlib::string::String>(arguments.next().expect("arity checked"))?
                }),
                Type::Path(path) if path.path.is_ident("usize") => Ok(quote! {
                    crate::runtime_builtins::input::copy::<usize>(&arguments.next().expect("arity checked"))?
                }),
                _ => Err(Error::new_spanned(input, "unsupported owned string argument")),
            }
        }).collect::<syn::Result<Vec<_>>>()?;
        let call = if shared {
            let call = method.invoke(Some(quote!(receiver)), inputs);
            quote! {
                let owner = arguments.next().expect("arity checked");
                crate::host_value::with_host_value::<rils_stdlib::stdlib::string::String, _>(&owner, |receiver| {
                    crate::runtime_builtins::output::value(#call)
                })?
            }
        } else if method.item.sig.receiver().is_some() {
            let call = method.invoke(Some(inputs[0].clone()), inputs.into_iter().skip(1));
            quote!(crate::runtime_builtins::output::value(#call))
        } else {
            let call = method.invoke(None, inputs);
            quote!(crate::runtime_builtins::output::value(#call))
        };
        calls.push(quote! {
            #symbol => Some((|| {
                if arguments.len() != #arity {
                    return Err(format!("{} expects {} arguments, found {}", #symbol, #arity, arguments.len()));
                }
                let mut arguments = arguments.into_iter();
                #call
            })()),
        });
        symbols.push(symbol);
    }
    if symbols.is_empty() {
        return Ok(TokenStream::new());
    }
    Ok(quote! {
        pub fn is_owned_symbol(symbol: &str) -> bool { false #(|| symbol == #symbols)* }
        pub fn call_owned_symbol(symbol: &str, arguments: Vec<crate::Value>, _context: &crate::runtime_builtins::NativeOwnedContext) -> Option<Result<crate::Value, String>> {
            match symbol { #(#calls)* _ => None }
        }
    })
}
