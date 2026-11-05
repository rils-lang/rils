//! Ordinary free functions share the declaration-owned native value bridge.
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Error, FnArg, Type};

use super::Input;

pub(super) fn helper(input: &Input) -> syn::Result<TokenStream> {
    let name = &input.function.sig.ident;
    let helper = format_ident!("__rils_bridge_{name}");
    let arity = input.function.sig.inputs.len();
    let mut imports = Vec::new();
    let mut arguments = Vec::new();
    if input.variadic() {
        let Some(FnArg::Typed(parameter)) = input.function.sig.inputs.first() else {
            unreachable!()
        };
        if !matches!(parameter.ty.as_ref(), Type::Reference(reference) if reference.mutability.is_none() && matches!(reference.elem.as_ref(), Type::Slice(_)))
        {
            return Err(Error::new_spanned(
                parameter,
                "variadic native function requires a shared slice",
            ));
        }
        imports.push(quote!(let converted = arguments.iter().map(|value| bridge.input(value)).collect::<std::result::Result<std::vec::Vec<_>, std::string::String>>()?;));
        arguments.push(quote!(&converted));
    } else {
        imports.push(quote! {
            if arguments.len() != #arity {
                return Err(format!("native function `{}` expects {} arguments, found {}", stringify!(#name), #arity, arguments.len()));
            }
        });
        for (index, parameter) in input.function.sig.inputs.iter().enumerate() {
            let FnArg::Typed(parameter) = parameter else {
                unreachable!()
            };
            let variable = format_ident!("argument_{index}");
            if matches!(parameter.ty.as_ref(), Type::Path(path)
                if input.function.sig.generics.type_params().any(|p| path.path.is_ident(&p.ident)))
            {
                arguments.push(quote!(&arguments[#index]));
            } else if let Type::Reference(reference) = parameter.ty.as_ref() {
                if reference.mutability.is_some() {
                    return Err(Error::new_spanned(
                        reference,
                        "native free-function mutable references require a place bridge",
                    ));
                }
                imports.push(quote!(let #variable = bridge.input(&arguments[#index])?;));
                arguments.push(quote!(&#variable));
            } else {
                arguments.push(quote!(bridge.input(&arguments[#index])?));
            }
        }
    }
    Ok(quote! {
        #[doc(hidden)]
        pub fn #helper<B: ::rils_stdlib::native::bridge::NativeBridge>(
            bridge: &B, arguments: &[B::Value]
        ) -> std::result::Result<B::Value, std::string::String> {
            #(#imports)*
            bridge.output(self::#name(#(#arguments),*))
        }
    })
}

pub(super) fn registry(input: &Input) -> TokenStream {
    let helper = format_ident!("__rils_bridge_{}", input.function.sig.ident);
    let module = input.module_segments().into_iter().skip(1);
    let path = quote!(::rils_stdlib::stdlib::#(#module::)*#helper);
    let language_path = &input.path;
    let language_path = quote!(#language_path).to_string().replace(' ', "");
    quote! {
        pub fn call_symbol(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
            if symbol != #language_path { return None; }
            Some(crate::standard_library::with_native_bridge(|bridge| #path(bridge, arguments)))
        }
    }
}
