//! Consuming string methods use owned argument frames, without payload clones.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, FnArg, Type};

use super::definition::Definition;

pub(super) fn tokens(definition: &Definition) -> syn::Result<TokenStream> {
    let mut symbols = Vec::new();
    let mut calls = Vec::new();
    for method in definition.methods().filter(|method| method.owned()) {
        let symbol = method.symbol();
        let arity = method.item.sig.inputs.len();
        let inputs = method.item.sig.inputs.iter().map(|input| {
            let ty = match input {
                FnArg::Receiver(_) => syn::parse_quote!(Self),
                FnArg::Typed(parameter) => *parameter.ty.clone(),
            };
            match &ty {
                Type::Path(path) if path.path.is_ident("Self") || path.path.is_ident("String") => Ok(quote! {
                    rils_stdlib::stdlib::string::String::from(
                        crate::host_value::RilsValue::new(arguments.next().expect("arity checked"))
                            .into_owned::<std::string::String>().map_err(|error| error.1)?
                    )
                }),
                Type::Path(path) if path.path.is_ident("usize") => Ok(quote! {
                    arguments.next().expect("arity checked").get_cloned::<usize>()?
                }),
                _ => Err(Error::new_spanned(input, "unsupported owned string argument")),
            }
        }).collect::<syn::Result<Vec<_>>>()?;
        let call = method.invoke(Some(inputs[0].clone()), inputs.into_iter().skip(1));
        calls.push(quote! {
            #symbol => Some((|| {
                if arguments.len() != #arity {
                    return Err(format!("{} expects {} arguments, found {}", #symbol, #arity, arguments.len()));
                }
                let mut arguments = arguments.into_iter();
                let result = #call;
                crate::runtime_builtins::native_output::NativeOutput::into_value(result)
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
