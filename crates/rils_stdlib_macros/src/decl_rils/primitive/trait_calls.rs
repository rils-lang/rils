//! Signature-driven numeric trait factories and consuming methods.

use proc_macro2::TokenStream as Tokens;
use quote::{format_ident, quote};
use syn::{Error, FnArg, ImplItem, ImplItemFn, ItemImpl, ItemMod, Path, ReturnType, Type};

use super::{Definition, Mapping};

fn methods(implementation: &ItemImpl) -> impl Iterator<Item = &ImplItemFn> {
    implementation.items.iter().filter_map(|item| match item {
        ImplItem::Fn(method) => Some(method),
        _ => None,
    })
}

pub(super) fn validate(implementation: &ItemImpl) -> syn::Result<()> {
    for member in &implementation.items {
        if let ImplItem::Type(item) = member {
            if item.generics.params.is_empty()
                && matches!(&item.ty, Type::Path(path) if path.path.is_ident("Self"))
            {
                continue;
            }
            return Err(Error::new_spanned(
                item,
                "numeric associated types must resolve to Self",
            ));
        }
        let ImplItem::Fn(method) = member else {
            return Err(Error::new_spanned(member, "unsupported numeric trait item"));
        };
        if method
            .sig
            .receiver()
            .is_some_and(|receiver| receiver.reference.is_some())
            || !method.sig.generics.params.is_empty()
            || method.sig.generics.where_clause.is_some()
            || method.sig.asyncness.is_some()
            || method.sig.unsafety.is_some()
            || method.sig.abi.is_some()
            || method.sig.variadic.is_some()
            || !matches!(&method.sig.output, ReturnType::Type(_, ty) if matches!(ty.as_ref(), Type::Path(path) if path.path.is_ident("Self")))
        {
            return Err(Error::new_spanned(
                method,
                "numeric trait bridge requires a non-generic factory or owned receiver returning Self",
            ));
        }
        for input in &method.sig.inputs {
            let FnArg::Typed(parameter) = input else {
                continue;
            };
            if !matches!(parameter.ty.as_ref(), Type::Path(path) if path.path.is_ident("Self") || path.path.get_ident().is_some_and(|name| matches!(rils_syntax::Type::from_primitive_name(&name.to_string()), Some(rils_syntax::Type::Integer(_) | rils_syntax::Type::Float(_) | rils_syntax::Type::Bool | rils_syntax::Type::Char))))
            {
                return Err(Error::new_spanned(
                    input,
                    "numeric trait argument requires Self or a Copy scalar value",
                ));
            }
        }
    }
    Ok(())
}

fn trait_name(implementation: &ItemImpl) -> &syn::Ident {
    &implementation
        .trait_
        .as_ref()
        .expect("trait impl")
        .1
        .segments
        .last()
        .unwrap()
        .ident
}

fn fallible_method(implementation: &ItemImpl, method: &ImplItemFn) -> Option<ImplItemFn> {
    let mut shadow = super::super::sum::fallible::method(method)?;
    let owner = trait_name(implementation);
    let name = &method.sig.ident;
    shadow.sig.ident = format_ident!("__rils_try_{owner}_{name}");
    shadow.vis = syn::parse_quote!(pub);
    shadow
        .attrs
        .push(syn::parse_quote!(#[allow(non_snake_case)]));
    Some(shadow)
}

pub(super) fn fallible_methods(implementation: &ItemImpl) -> Vec<ImplItemFn> {
    methods(implementation)
        .filter_map(|method| fallible_method(implementation, method))
        .collect()
}

fn symbol(
    definition: &Definition,
    mapping: &Mapping,
    implementation: &ItemImpl,
    method: &ImplItemFn,
) -> String {
    let family = if definition.float {
        "core::float"
    } else {
        "core::integer"
    };
    format!(
        "{family}::{}::{}::{}",
        mapping.primitive,
        trait_name(implementation),
        method.sig.ident
    )
}

pub(super) fn members(definition: &Definition, mapping: &Mapping) -> syn::Result<Vec<Tokens>> {
    let mut members = super::associated::members(definition, mapping)?;
    for implementation in definition.implementations(mapping) {
        let trait_name = trait_name(implementation).to_string();
        for method in methods(implementation) {
            let name = method.sig.ident.to_string();
            let symbol = symbol(definition, mapping, implementation, method);
            let documentation = super::super::documentation(&method.attrs);
            let names = super::super::parameter_names(&method.sig);
            let parameters = method
                .sig
                .inputs
                .iter()
                .filter_map(|input| match input {
                    FnArg::Typed(parameter) => Some(crate::type_patterns::tokens(&parameter.ty)),
                    _ => None,
                })
                .collect::<syn::Result<Vec<_>>>()?;
            let (kind, receiver) = if method.sig.receiver().is_some() {
                (
                    quote!(crate::BuiltinMemberKind::Method),
                    quote!(Some(crate::ReceiverMode::Owned)),
                )
            } else {
                (
                    quote!(crate::BuiltinMemberKind::AssociatedFunction),
                    quote!(None),
                )
            };
            members.push(quote! {
                crate::BuiltinMember {
                    name: #name, trait_name: Some(#trait_name), kind: #kind,
                    signature: Some(crate::BuiltinSignature {
                        parameter_capabilities: &[],
                        parameter_names: &[#(#names),*],
                        parameters: &[#(#parameters),*], result: crate::TypePattern::SelfType, variadic: false,
                    }),
                    value_type: None, receiver: #receiver, native_symbol: Some(#symbol), native_bridge: true,
                    required: true, type_parameters: &[], documentation: #documentation,
                }
            });
        }
    }
    Ok(members)
}

pub(super) fn registry_tokens(path: Path, module: ItemMod) -> syn::Result<Option<Tokens>> {
    let definition = Definition::parse(path, module)?;
    let mut constructors = Vec::new();
    let mut constructor_calls = Vec::new();
    let mut owned = Vec::new();
    let mut owned_calls = Vec::new();
    let family = if definition.float {
        format_ident!("float")
    } else {
        format_ident!("integer")
    };
    for mapping in &definition.family {
        let (symbols, calls) = super::associated::registry(&definition, mapping);
        owned.extend(symbols);
        owned_calls.extend(calls);
        let primitive = &mapping.primitive;
        let variant = mapping.variant();
        let expected_type = if definition.float {
            quote!(crate::Type::Float(crate::FloatType::#variant))
        } else {
            quote!(crate::Type::Integer(crate::IntegerType::#variant))
        };
        let owner = quote!(rils_stdlib::stdlib::#family::Number<#primitive>);
        for implementation in definition.implementations(mapping) {
            let trait_path = &implementation.trait_.as_ref().unwrap().1;
            for method in methods(implementation) {
                let name = &method.sig.ident;
                let symbol = symbol(&definition, mapping, implementation, method);
                let arity = method.sig.inputs.len();
                let inputs = method.sig.inputs.iter().enumerate().map(|(index, input)| {
                    if matches!(input, FnArg::Receiver(_)) || matches!(input, FnArg::Typed(parameter) if matches!(parameter.ty.as_ref(), Type::Path(path) if path.path.is_ident("Self"))) {
                        quote!(crate::runtime_builtins::input::copy::<#owner>(&arguments[#index])?)
                    } else {
                        let FnArg::Typed(parameter) = input else { unreachable!() };
                        let ty = &parameter.ty;
                        quote!(crate::runtime_builtins::input::copy::<#ty>(&arguments[#index])?)
                    }
                });
                let call = if let Some(shadow) = fallible_method(implementation, method) {
                    let name = shadow.sig.ident;
                    quote!(<#owner>::#name(#(#inputs),*)?)
                } else {
                    quote!(<#owner as #trait_path>::#name(#(#inputs),*))
                };
                let witness = if method.sig.receiver().is_none() {
                    quote! {
                        let actual = #expected_type;
                        if expected != Some(&actual) {
                            return Err(format!("{} expects result type {}, found {:?}", #symbol, actual, expected));
                        }
                    }
                } else {
                    quote!()
                };
                let arm = quote! {
                    #symbol => Some((|| {
                        if arguments.len() != #arity {
                            return Err(format!("{} expects {} arguments, found {}", #symbol, #arity, arguments.len()));
                        }
                        #witness
                        let result = #call;
                        crate::runtime_builtins::output::value(result)
                    })()),
                };
                if method.sig.receiver().is_some() {
                    owned.push(symbol);
                    owned_calls.push(arm);
                } else {
                    constructors.push(symbol);
                    constructor_calls.push(arm);
                }
            }
        }
    }
    if constructors.is_empty() && owned.is_empty() {
        return Ok(None);
    }
    let constructors = (!constructors.is_empty()).then(|| quote! {
        pub fn is_constructor_symbol(symbol: &str) -> bool { false #(|| symbol == #constructors)* }
        pub fn call_constructor_symbol(symbol: &str, arguments: Vec<crate::Value>, _context: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>) -> Option<Result<crate::Value, String>> {
            match symbol { #(#constructor_calls)* _ => None }
        }
    });
    let owned = (!owned.is_empty()).then(|| quote! {
        pub fn is_owned_symbol(symbol: &str) -> bool { false #(|| symbol == #owned)* }
        pub fn call_owned_symbol(symbol: &str, arguments: Vec<crate::Value>, _context: &crate::runtime_builtins::NativeOwnedContext) -> Option<Result<crate::Value, String>> {
            match symbol { #(#owned_calls)* _ => None }
        }
    });
    Ok(Some(quote! { #constructors #owned }))
}
