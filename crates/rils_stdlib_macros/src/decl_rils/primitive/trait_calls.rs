//! Signature-driven numeric trait factories and consuming methods.

use crate::native_entries::Table;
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

fn is_self_path(ty: &Type) -> bool {
    matches!(ty, Type::Path(path) if path.path.is_ident("Self"))
}

fn is_result_of_self(ty: &Type) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };
    let Some(last) = path.path.segments.last() else {
        return false;
    };
    if last.ident != "Result" {
        return false;
    }
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return false;
    };
    args.args.len() == 2
        && matches!(args.args.first(), Some(syn::GenericArgument::Type(ok)) if is_self_path(ok))
}

fn is_str_ref(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Reference(reference)
            if reference.mutability.is_none()
                && matches!(reference.elem.as_ref(), Type::Path(path) if path.path.is_ident("str"))
    )
}

pub(super) fn validate(implementation: &ItemImpl) -> syn::Result<()> {
    for member in &implementation.items {
        if let ImplItem::Type(item) = member {
            if item.generics.params.is_empty()
                && (is_self_path(&item.ty) || crate::type_patterns::tokens(&item.ty).is_ok())
            {
                continue;
            }
            return Err(Error::new_spanned(
                item,
                "numeric associated types must be non-generic supported types",
            ));
        }
        let ImplItem::Fn(method) = member else {
            return Err(Error::new_spanned(member, "unsupported numeric trait item"));
        };
        let valid_return = matches!(
            &method.sig.output,
            ReturnType::Type(_, ty) if is_self_path(ty) || is_result_of_self(ty)
        );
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
            || !valid_return
        {
            return Err(Error::new_spanned(
                method,
                "numeric trait bridge requires a non-generic factory or owned receiver returning Self or Result<Self, E>",
            ));
        }
        for input in &method.sig.inputs {
            let FnArg::Typed(parameter) = input else {
                continue;
            };
            let supported_param = is_str_ref(parameter.ty.as_ref())
                || matches!(parameter.ty.as_ref(), Type::Path(path) if path.path.is_ident("Self") || path.path.get_ident().is_some_and(|name| matches!(rils_syntax::Type::from_primitive_name(&name.to_string()), Some(rils_syntax::Type::Integer(_) | rils_syntax::Type::Float(_) | rils_syntax::Type::Bool | rils_syntax::Type::Char))));
            if !supported_param {
                return Err(Error::new_spanned(
                    input,
                    "numeric trait argument requires Self, &str, or a Copy scalar value",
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
            let result = match &method.sig.output {
                ReturnType::Type(_, ty) if is_self_path(ty) => quote!(crate::TypePattern::SelfType),
                ReturnType::Type(_, ty) => super::associated::concrete_pattern(ty, mapping)?,
                ReturnType::Default => quote!(crate::TypePattern::Unit),
            };
            members.push(quote! {
                crate::BuiltinMember {
                    name: #name, trait_name: Some(#trait_name), kind: #kind,
                    signature: Some(crate::BuiltinSignature {
                        parameter_capabilities: &[],
                        parameter_names: &[#(#names),*],
                        parameters: &[#(#parameters),*], result: #result, variadic: false,
                    }),
                    value_type: None, receiver: #receiver, native_symbol: Some(#symbol), native_bridge: true,
                    required: true, borrows_from_receiver_only: false, type_parameters: &[], documentation: #documentation,
                }
            });
        }
    }
    Ok(members)
}

pub(super) fn registry_tokens(path: Path, module: ItemMod) -> syn::Result<Option<Tokens>> {
    let definition = Definition::parse(path, module)?;

    let mut constructor_calls = Vec::new();

    let mut owned_calls = Vec::new();
    let family = if definition.float {
        format_ident!("float")
    } else {
        format_ident!("integer")
    };
    for mapping in &definition.family {
        owned_calls.extend(super::associated::registry(&definition, mapping));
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
                let returns_self =
                    matches!(&method.sig.output, ReturnType::Type(_, ty) if is_self_path(ty));
                let is_constructor = method.sig.receiver().is_none() && returns_self;
                let mut prep = Vec::new();
                let mut inputs = Vec::new();
                for (index, input) in method.sig.inputs.iter().enumerate() {
                    if matches!(input, FnArg::Receiver(_))
                        || matches!(input, FnArg::Typed(parameter) if is_self_path(parameter.ty.as_ref()))
                    {
                        inputs.push(quote!(crate::runtime_builtins::input::copy::<#owner>(&arguments[#index])?));
                    } else {
                        let FnArg::Typed(parameter) = input else {
                            unreachable!()
                        };
                        if is_str_ref(parameter.ty.as_ref()) {
                            let arg = format_ident!("arg_{index}");
                            prep.push(quote!(let #arg = crate::runtime_builtins::input::str_text(&arguments[#index])?;));
                            inputs.push(quote!(&#arg));
                        } else {
                            let ty = &parameter.ty;
                            inputs.push(quote!(crate::runtime_builtins::input::copy::<#ty>(&arguments[#index])?));
                        }
                    }
                }
                let call = if let Some(shadow) = fallible_method(implementation, method) {
                    let name = shadow.sig.ident;
                    quote!(<#owner>::#name(#(#inputs),*)?)
                } else {
                    quote!(<#owner as #trait_path>::#name(#(#inputs),*))
                };
                let witness = if is_constructor {
                    quote! {
                        let actual = #expected_type;
                        if expected != Some(&actual) {
                            return Err(format!("{} expects result type {}, found {:?}", #symbol, actual, expected));
                        }
                    }
                } else {
                    quote!()
                };
                let arm = (
                    symbol.clone(),
                    quote!((|| {
                        if arguments.len() != #arity {
                            return Err(format!("{} expects {} arguments, found {}", #symbol, #arity, arguments.len()));
                        }
                        #witness
                        #(#prep)*
                        let result = #call;
                        crate::runtime_builtins::output::value(result)
                    })()),
                );
                if is_constructor {
                    constructor_calls.push(arm);
                } else {
                    owned_calls.push(arm);
                }
            }
        }
    }
    if constructor_calls.is_empty() && owned_calls.is_empty() {
        return Ok(None);
    }
    let constructors =
        (!constructor_calls.is_empty()).then(|| Table::Constructor.emit(constructor_calls));
    let owned = (!owned_calls.is_empty()).then(|| Table::Owned.emit(owned_calls));
    Ok(Some(quote!(#constructors #owned)))
}
