//! Calls into explicitly mapped Rust wrappers, derived from exported signatures.

use super::*;
use proc_macro2::TokenStream as Tokens;
use quote::format_ident;

mod output;

pub(super) fn tokens(definition: &Definition) -> syn::Result<Option<Tokens>> {
    let Some(wrapper) = opaque::parameter(&definition.item)? else {
        return Ok(None);
    };
    let rust = opaque::erased_type(&definition.item, &wrapper);
    let parameters = storage::language_parameters(&definition.item)?;
    let module = &definition.path;
    let mut borrowed = Vec::new();
    let mut owned = Vec::new();
    let mut owned_symbols = Vec::new();
    let mut constructors = Vec::new();
    let mut constructor_symbols = Vec::new();
    for (method, implementation) in definition
        .methods
        .iter()
        .map(|method| (method, None))
        .chain(
            exported_trait_methods(definition)
                .map(|(method, implementation)| (method, Some(implementation))),
        )
    {
        if !method.sig.generics.params.is_empty() || method.sig.generics.where_clause.is_some() {
            return Err(Error::new_spanned(
                &method.sig,
                "opaque calls cannot erase method type parameters or constraints",
            ));
        }
        let name = &method.sig.ident;
        let symbol = format!("{}::{name}", quote!(#module).to_string().replace(' ', ""));
        let arity = method.sig.inputs.len();
        let receiver = method.sig.receiver();
        if receiver
            .is_some_and(|receiver| receiver.reference.is_some() && receiver.mutability.is_some())
        {
            return Err(Error::new_spanned(
                &method.sig,
                "opaque calls currently support owned and shared receivers",
            ));
        }
        let shared = receiver.is_some_and(|receiver| receiver.reference.is_some());
        let has_receiver = receiver.is_some();
        if shared && arity != 1 {
            return Err(Error::new_spanned(
                &method.sig,
                "opaque shared calls currently require no additional arguments",
            ));
        }
        let target = if let Some(implementation) = implementation {
            let (_, path, _) = implementation.trait_.as_ref().expect("trait impl");
            quote!(<#rust as #path>::#name)
        } else {
            quote!(<#rust>::#name)
        };
        let output_type = match &method.sig.output {
            ReturnType::Default => syn::parse_quote!(()),
            ReturnType::Type(_, ty) => *ty.clone(),
        };
        let convert = output::tokens(
            &output_type,
            &parameters,
            quote!(result),
            quote!(&result_type),
        )?;
        let result_context = output::scalar_leaf(&output_type, &parameters)
            .then(|| quote!(call.fresh_result_context();));
        let finish = quote! {
            #result_context
            let result_type = call.result_type();
            let result = #convert?;
            call.finish(result)
        };
        let checked = |body: Tokens| {
            quote! {
                #symbol => Some(if arguments.len() == #arity { (|| { #body })() }
                    else { Err(format!("native method `{}` expects {} arguments, found {}", #symbol, #arity, arguments.len())) }),
            }
        };
        if shared {
            borrowed.push(checked(quote! {
                #[allow(unused_mut)]
                let mut call = crate::runtime_builtins::opaque::Call::borrowed::<#rust>(symbol, &arguments[0])?;
                let result = call.shared::<#rust, _>(#target)?;
                #finish
            }));
            continue;
        }
        let mut conversions = Vec::new();
        let mut inputs = Vec::new();
        if has_receiver {
            conversions.push(quote! {
                let receiver = call.take::<#rust>(arguments.next().expect("arity checked"))?;
            });
            inputs.push(quote!(receiver));
        }
        for (index, argument) in method
            .sig
            .inputs
            .iter()
            .filter_map(|argument| match argument {
                FnArg::Typed(argument) => Some(argument),
                _ => None,
            })
            .enumerate()
        {
            let ident = format_ident!("argument_{index}");
            let ty = &argument.ty;
            let conversion = if is_parameter(ty, &parameters) {
                quote!(call.argument(value, #index)?)
            } else if matches!(ty.as_ref(), Type::Path(path) if path.path.is_ident("Self")) {
                quote!(call.take::<#rust>(value)?)
            } else if is_scalar(ty) {
                quote!(<#ty as crate::runtime_builtins::native_value::NativeValue>::from_owned_value(value)?)
            } else {
                return Err(Error::new_spanned(
                    ty,
                    "opaque input must be an owned type parameter, Self or a native scalar",
                ));
            };
            conversions.push(quote! {
                let value = arguments.next().expect("arity checked");
                let #ident = #conversion;
            });
            inputs.push(quote!(#ident));
        }
        let arguments = (arity != 0).then(|| quote!(let mut arguments = arguments.into_iter();));
        let body = quote! {
            #[allow(unused_mut)]
            let mut call = crate::runtime_builtins::opaque::Call::owned::<#rust>(symbol, &arguments, context, expected, #has_receiver)?;
            #arguments
            #(#conversions)*
            let result = #target(#(#inputs),*);
            #finish
        };
        owned_symbols.push(symbol.clone());
        owned.push(checked(body.clone()));
        borrowed.push(checked(quote!(Err(
            "owned native call requires an owned argument frame".into()
        ))));
        if !has_receiver && matches!(&output_type, Type::Path(path) if path.path.is_ident("Self")) {
            constructor_symbols.push(symbol.clone());
            constructors.push(checked(body));
        }
    }
    let owned_dispatch = (!owned_symbols.is_empty()).then(|| quote! {
        pub fn is_owned_symbol(symbol: &str) -> bool { [#(#owned_symbols),*].contains(&symbol) }
        pub fn call_owned_symbol(symbol: &str, arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext) -> Option<Result<crate::Value, String>> {
            let expected = None;
            match symbol { #(#owned)* _ => None }
        }
    });
    let constructor_dispatch = (!constructor_symbols.is_empty()).then(|| quote! {
        pub fn is_constructor_symbol(symbol: &str) -> bool { [#(#constructor_symbols),*].contains(&symbol) }
        pub fn call_constructor_symbol(symbol: &str, arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>) -> Option<Result<crate::Value, String>> {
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

fn is_parameter(ty: &Type, parameters: &[syn::Ident]) -> bool {
    matches!(ty, Type::Path(path) if parameters.iter().any(|parameter| path.path.is_ident(parameter)))
}

fn is_scalar(ty: &Type) -> bool {
    matches!(ty, Type::Tuple(tuple) if tuple.elems.is_empty())
        || matches!(ty, Type::Path(path) if path.path.segments.last().is_some_and(|segment|
            matches!(segment.arguments, PathArguments::None) && !segment.ident.eq("Self")))
}
