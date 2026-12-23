//! Associated values and functions use the ordinary declaration/native registry.

use proc_macro2::TokenStream as Tokens;
use quote::{ToTokens, format_ident, quote};
use syn::{FnArg, ImplItemFn, ReturnType, Type};

use super::{Definition, Mapping};

fn methods<'a>(
    definition: &'a Definition,
    mapping: &'a Mapping,
) -> impl Iterator<Item = &'a ImplItemFn> {
    definition
        .methods
        .iter()
        .filter(|entry| {
            entry.applies(mapping)
                && (entry.method.sig.receiver().is_none() || entry.is_instance_specific())
        })
        .map(|entry| &entry.method)
}

fn symbol(definition: &Definition, mapping: &Mapping, method: &ImplItemFn) -> String {
    format!(
        "{}::{}::{}",
        definition
            .path
            .to_token_stream()
            .to_string()
            .replace(' ', ""),
        mapping.primitive,
        method.sig.ident
    )
}

pub(super) fn concrete_pattern(ty: &Type, mapping: &Mapping) -> syn::Result<Tokens> {
    if matches!(ty, Type::Path(path) if path.path.is_ident("Integer")) {
        return Ok(quote!(TypePattern::AnyInteger));
    }
    let ty = syn::parse2(super::definition::replace_ident(
        ty.to_token_stream(),
        &format_ident!("Self"),
        &mapping.primitive,
    ))?;
    crate::type_patterns::tokens(&ty)
}

pub(super) fn members(definition: &Definition, mapping: &Mapping) -> syn::Result<Vec<Tokens>> {
    methods(definition, mapping).map(|method| {
        let name = method.sig.ident.to_string();
        let symbol = symbol(definition, mapping, method);
        let documentation = super::super::documentation(&method.attrs);
        let ReturnType::Type(_, result) = &method.sig.output else {
            return Err(syn::Error::new_spanned(method, "associated member requires a return type"));
        };
        let result = concrete_pattern(result, mapping)?;
        let has_receiver = method.sig.receiver().is_some();
        let names = super::super::parameter_names(&method.sig);
        let parameters = method.sig.inputs.iter().skip(usize::from(has_receiver)).map(|input| {
            let FnArg::Typed(parameter) = input else { unreachable!() };
            concrete_pattern(&parameter.ty, mapping)
        }).collect::<syn::Result<Vec<_>>>()?;
        let constant = method.attrs.iter().any(|attr| attr.path().is_ident("constant"));
        if constant && (!parameters.is_empty() || has_receiver) {
            return Err(syn::Error::new_spanned(method, "constant cannot have parameters"));
        }
        let (kind, value_type, receiver) = if constant {
            (quote!(crate::BuiltinMemberKind::Constant), quote!(Some(#result)), quote!(None))
        } else if has_receiver {
            (quote!(crate::BuiltinMemberKind::Method), quote!(None), quote!(Some(crate::ReceiverMode::Owned)))
        } else {
            (quote!(crate::BuiltinMemberKind::AssociatedFunction), quote!(None), quote!(None))
        };
        Ok(quote! {
            crate::BuiltinMember {
                name: #name, trait_name: None, kind: #kind,
                signature: Some(crate::BuiltinSignature { parameter_names: &[#(#names),*], parameter_capabilities: &[], parameters: &[#(#parameters),*], result: #result, variadic: false }),
                value_type: #value_type, receiver: #receiver, native_symbol: Some(#symbol), native_bridge: true,
                required: true, borrows_from_receiver_only: false, type_parameters: &[], documentation: #documentation,
            }
        })
    }).collect()
}

pub(super) fn registry(
    definition: &Definition,
    mapping: &Mapping,
) -> Vec<crate::native_entries::Entry> {
    let family = if definition.float {
        format_ident!("float")
    } else {
        format_ident!("integer")
    };
    let primitive = &mapping.primitive;
    let owner = quote!(rils_stdlib::stdlib::#family::Number<#primitive>);
    let mut calls = Vec::new();
    for method in methods(definition, mapping) {
        let name = &method.sig.ident;
        let symbol = symbol(definition, mapping, method);
        let has_receiver = method.sig.receiver().is_some();
        let arity = method.sig.inputs.len();
        let inputs = method.sig.inputs.iter().enumerate().skip(usize::from(has_receiver)).map(|(index, input)| {
            let FnArg::Typed(parameter) = input else { unreachable!() };
            if matches!(parameter.ty.as_ref(), Type::Path(path) if path.path.is_ident("Self")) {
                quote!(crate::runtime_builtins::input::copy::<#owner>(&arguments[#index])?)
            } else if matches!(parameter.ty.as_ref(), Type::Path(path) if path.path.is_ident("Integer")) {
                quote!(crate::runtime_builtins::input::copy::<rils_stdlib::stdlib::integer::Integer>(&arguments[#index])?)
            } else {
                let ty = &parameter.ty;
                quote!(crate::runtime_builtins::input::copy::<#ty>(&arguments[#index])?)
            }
        });
        let call = if has_receiver {
            quote! {
                let native_self: #owner = crate::runtime_builtins::input::copy(&arguments[0])?;
                native_self.#name(#(#inputs),*)
            }
        } else {
            quote!(<#owner>::#name(#(#inputs),*))
        };
        calls.push((symbol.clone(), quote!({
                if arguments.len() != #arity {
                    return Err(format!("{} expects {} arguments, found {}", #symbol, #arity, arguments.len()));
                }
                crate::runtime_builtins::output::value({ #call })
            })));
    }
    calls
}
