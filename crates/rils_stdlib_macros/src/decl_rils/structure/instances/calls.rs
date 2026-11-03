//! Signature-derived calls for finite concrete native representations.
use super::*;
use quote::format_ident;

pub(in crate::decl_rils::structure) fn tokens(
    definition: &Definition,
) -> syn::Result<Option<Tokens>> {
    let Some(specification) = specification(&definition.item)? else {
        return Ok(None);
    };
    let module = &definition.path;
    let wrapper = &specification.wrapper;
    let mut borrowed = Vec::new();
    let mut constructors = Vec::new();
    let mut constructor_symbols = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (method, implementation) in definition
        .methods
        .iter()
        .map(|m| (m, None))
        .chain(exported_trait_methods(definition).map(|(m, i)| (m, Some(i))))
    {
        if !method.sig.generics.params.is_empty() || method.sig.generics.where_clause.is_some() {
            return Err(Error::new_spanned(
                method,
                "native instance methods cannot have method type parameters",
            ));
        }
        let name = &method.sig.ident;
        if !seen.insert(name.to_string()) {
            return Err(Error::new_spanned(
                name,
                "overlapping native instance method",
            ));
        }
        let symbol = format!(
            "{}::{name}",
            module.to_token_stream().to_string().replace(' ', "")
        );
        let arity = method.sig.inputs.len();
        let receiver = method.sig.receiver();
        if receiver.is_some_and(|r| r.reference.is_none()) {
            return Err(Error::new_spanned(
                method,
                "native instance methods currently require a borrowed receiver",
            ));
        }
        let output = match &method.sig.output {
            ReturnType::Default => syn::parse_quote!(()),
            ReturnType::Type(_, ty) => {
                if let Some(implementation) = implementation {
                    normalize_trait_type(ty, implementation)?
                } else {
                    *ty.clone()
                }
            }
        };
        let constructor = receiver.is_none();
        if constructor && !matches!(&output, Type::Path(p) if p.path.is_ident("Self")) {
            return Err(Error::new_spanned(
                method,
                "native instance factories must return Self",
            ));
        }
        let mut instances = Vec::new();
        for argument in &specification.arguments {
            let rust = quote!(#wrapper<#argument>);
            let mut substitute = Substitute {
                parameter: &specification.parameter,
                argument,
            };
            let output = substitute.fold_type(output.clone());
            let finish = output_tokens(&output, &rust, quote!(result))?;
            let target = if let Some(implementation) = implementation {
                let path = substitute.fold_path(implementation.trait_.as_ref().unwrap().1.clone());
                quote!(<#rust as #path>::#name)
            } else {
                quote!(<#rust>::#name)
            };
            let mut values = Vec::new();
            let mut conversions = Vec::new();
            let mut borrows = Vec::new();
            let mut witness = None;
            if receiver.is_some() {
                values.push(quote!(receiver));
            }
            for (index, input) in method.sig.inputs.iter().enumerate() {
                let FnArg::Typed(input) = input else {
                    continue;
                };
                let original = &input.ty;
                let ty = substitute.fold_type(*original.clone());
                let local = format_ident!("argument_{index}");
                if let Type::Reference(reference) = &ty {
                    if reference.mutability.is_some()
                        || !matches!(reference.elem.as_ref(), Type::Path(p) if p.path.is_ident("Self"))
                    {
                        return Err(Error::new_spanned(
                            input,
                            "native instance borrowed inputs currently require &Self",
                        ));
                    }
                    borrows.push((index, local.clone()));
                } else if is_scalar(&ty) {
                    conversions.push(quote!(let #local = <#ty as crate::runtime_builtins::native_value::NativeValue>::from_value(&arguments[#index])?;));
                    if matches!(original.as_ref(), Type::Path(p) if p.path.is_ident(&specification.parameter))
                    {
                        witness = Some(
                            quote!(crate::Type::of_value(&arguments[#index]) == Some(<#ty as crate::runtime_builtins::native_output::NativeOutput>::output_type())),
                        );
                    }
                } else {
                    return Err(Error::new_spanned(
                        input,
                        "unsupported native instance input",
                    ));
                }
                values.push(quote!(#local));
            }
            let mut invoke = quote!({ let result = #target(#(#values),*); #finish });
            for (index, local) in borrows.into_iter().rev() {
                invoke = quote!(crate::runtime_builtins::instance::shared::<#rust, _>(&arguments[#index], |#local| #invoke)?);
            }
            if let Some(receiver) = receiver {
                let access = if receiver.mutability.is_some() {
                    format_ident!("mutable")
                } else {
                    format_ident!("shared")
                };
                invoke = quote!(crate::runtime_builtins::instance::#access::<#rust, _>(&arguments[0], |receiver| #invoke)?);
            }
            let selected = if constructor {
                let witness = witness.ok_or_else(|| {
                    Error::new_spanned(
                        method,
                        "instance factory needs a type-parameter input to infer its result",
                    )
                })?;
                quote!(expected.filter(|ty| ty.is_concrete_type()).map_or_else(|| #witness, |ty| ty == &<#rust as rils_native::NativeInstance>::native_type()))
            } else {
                quote!(receiver_type.as_ref() == Some(&<#rust as rils_native::NativeInstance>::native_type()))
            };
            instances.push(quote! {
                if #selected { #(#conversions)* return #invoke; }
            });
        }
        let body = quote! {
            if arguments.len() != #arity { return Err(format!("native method {} expects {} arguments, found {}", #symbol, #arity, arguments.len())); }
            #(#instances)*
            Err(format!("unsupported native instance for {}", #symbol))
        };
        if constructor {
            constructor_symbols.push(symbol.clone());
            constructors.push(quote!(#symbol => Some((|| { #body })()),));
        } else {
            borrowed.push(quote!(#symbol => Some((|| {
                let receiver_type = arguments.first().and_then(crate::runtime_builtins::instance::receiver_type);
                #body
            })()),));
        }
    }
    let constructor_dispatch = (!constructors.is_empty()).then(|| quote! {
        pub fn is_constructor_symbol(symbol: &str) -> bool { [#(#constructor_symbols),*].contains(&symbol) }
        pub fn call_constructor_symbol(symbol: &str, arguments: Vec<crate::Value>, _: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>) -> Option<Result<crate::Value, String>> {
            match symbol { #(#constructors)* _ => None }
        }
    });
    Ok(Some(quote! {
        pub fn call_symbol(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
            match symbol { #(#borrowed)* _ => { let _ = arguments; None } }
        }
        #constructor_dispatch
    }))
}

fn output_tokens(ty: &Type, rust: &Tokens, value: Tokens) -> syn::Result<Tokens> {
    if matches!(ty, Type::Path(path) if path.path.is_ident("Self")) {
        return Ok(quote!(crate::runtime_builtins::instance::value::<#rust>(#value)));
    }
    if let Type::Path(path) = ty
        && let Some(segment) = path.path.segments.last()
        && segment.ident == "Option"
        && let PathArguments::AngleBracketed(arguments) = &segment.arguments
        && let Some(GenericArgument::Type(inner)) = arguments.args.first()
    {
        if arguments.args.len() != 1
            || !(is_scalar(inner) || matches!(inner, Type::Path(p) if p.path.is_ident("Self")))
        {
            return Err(Error::new_spanned(
                ty,
                "native instance Option output requires Self or a scalar",
            ));
        }
        let child = output_tokens(inner, rust, quote!(value))?;
        let child_type = if matches!(inner, Type::Path(p) if p.path.is_ident("Self")) {
            quote!(<#rust as rils_native::NativeInstance>::native_type())
        } else {
            quote!(<#inner as crate::runtime_builtins::native_output::NativeOutput>::output_type())
        };
        return Ok(quote! {
            crate::runtime_builtins::NativeOwnedContext::default().storage().construct_option(
                &crate::Type::Option(Box::new(#child_type)),
                match #value { Some(value) => Some(#child?), None => None },
            )
        });
    }
    if is_scalar(ty) {
        return Ok(
            quote!(<#ty as crate::runtime_builtins::native_output::NativeOutput>::into_value(#value)),
        );
    }
    Err(Error::new_spanned(ty, "unsupported native instance output"))
}
