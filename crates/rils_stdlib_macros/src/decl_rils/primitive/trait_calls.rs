//! Trait factories use their concrete Rust implementation and shared native output.

use proc_macro2::TokenStream as Tokens;
use quote::{format_ident, quote};
use syn::{Error, FnArg, ImplItem, ImplItemFn, ItemImpl, ItemMod, Path, ReturnType, Type};

use super::{Definition, Mapping};

pub(super) fn validate(implementation: &ItemImpl) -> syn::Result<()> {
    for member in &implementation.items {
        let ImplItem::Fn(method) = member else {
            return Err(Error::new_spanned(
                member,
                "numeric trait bridges currently support method items only",
            ));
        };
        if method.sig.receiver().is_some()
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
                "numeric trait bridge requires a non-generic associated function returning Self",
            ));
        }
        for input in &method.sig.inputs {
            let FnArg::Typed(parameter) = input else {
                unreachable!()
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
    let primitive = &mapping.primitive;
    let trait_name = &implementation
        .trait_
        .as_ref()
        .expect("validated trait impl")
        .1
        .segments
        .last()
        .expect("trait name")
        .ident;
    format!("{family}::{primitive}::{trait_name}::{}", method.sig.ident)
}

pub(super) fn members(definition: &Definition, mapping: &Mapping) -> syn::Result<Vec<Tokens>> {
    let mut members = Vec::new();
    for implementation in &definition.exported_impls {
        let trait_name = implementation
            .trait_
            .as_ref()
            .expect("trait impl")
            .1
            .segments
            .last()
            .expect("trait name")
            .ident
            .to_string();
        for member in &implementation.items {
            let ImplItem::Fn(method) = member else {
                unreachable!()
            };
            let name = method.sig.ident.to_string();
            let symbol = symbol(definition, mapping, implementation, method);
            let documentation = super::super::documentation(&method.attrs);
            let parameters = method
                .sig
                .inputs
                .iter()
                .map(|input| {
                    let FnArg::Typed(parameter) = input else {
                        unreachable!()
                    };
                    crate::type_patterns::tokens(&parameter.ty)
                })
                .collect::<syn::Result<Vec<_>>>()?;
            members.push(quote! {
                crate::BuiltinMember {
                    name: #name,
                    trait_name: Some(#trait_name),
                    kind: crate::BuiltinMemberKind::AssociatedFunction,
                    signature: Some(crate::BuiltinSignature {
                        parameters: &[#(#parameters),*], result: crate::TypePattern::SelfType, variadic: false,
                    }),
                    value_type: None,
                    receiver: None,
                    native_symbol: Some(#symbol),
                    native_bridge: true,
                    required: true,
                    type_parameters: &[],
                    documentation: #documentation,
                }
            });
        }
    }
    Ok(members)
}

pub(super) fn registry_tokens(path: Path, module: ItemMod) -> syn::Result<Option<Tokens>> {
    let definition = Definition::parse(path, module)?;
    let mut symbols = Vec::new();
    let mut calls = Vec::new();
    let family = if definition.float {
        format_ident!("float")
    } else {
        format_ident!("integer")
    };
    for mapping in &definition.family {
        let primitive = &mapping.primitive;
        let variant = mapping.variant();
        let expected_type = if definition.float {
            quote!(crate::Type::Float(crate::FloatType::#variant))
        } else {
            quote!(crate::Type::Integer(crate::IntegerType::#variant))
        };
        let owner = quote!(rils_stdlib::stdlib::#family::Number<#primitive>);
        for implementation in &definition.exported_impls {
            let trait_path = &implementation.trait_.as_ref().expect("trait impl").1;
            for member in &implementation.items {
                let ImplItem::Fn(method) = member else {
                    unreachable!()
                };
                let name = &method.sig.ident;
                let symbol = symbol(&definition, mapping, implementation, method);
                let arity = method.sig.inputs.len();
                let inputs = method.sig.inputs.iter().enumerate().map(|(index, input)| {
                    let FnArg::Typed(parameter) = input else { unreachable!() };
                    if matches!(parameter.ty.as_ref(), Type::Path(path) if path.path.is_ident("Self")) {
                        quote!(<#owner as crate::numeric::native::NativeInput>::from_value(&arguments[#index])?)
                    } else {
                        let ty = &parameter.ty;
                        quote!(arguments[#index].get_cloned::<#ty>()?)
                    }
                });
                calls.push(quote! {
                    #symbol => Some((|| {
                        if arguments.len() != #arity {
                            return Err(format!("{} expects {} arguments, found {}", #symbol, #arity, arguments.len()));
                        }
                        let actual = #expected_type;
                        if expected != Some(&actual) {
                            return Err(format!("{} expects result type {}, found {:?}", #symbol, actual, expected));
                        }
                        let result = <#owner as #trait_path>::#name(#(#inputs),*);
                        crate::runtime_builtins::native_output::NativeOutput::into_value(result)
                    })()),
                });
                symbols.push(symbol);
            }
        }
    }
    if symbols.is_empty() {
        return Ok(None);
    }
    Ok(Some(quote! {
        pub fn is_constructor_symbol(symbol: &str) -> bool {
            matches!(symbol, #(#symbols)|*)
        }

        pub fn call_constructor_symbol(
            symbol: &str,
            arguments: Vec<crate::Value>,
            _context: &crate::runtime_builtins::NativeOwnedContext,
            expected: Option<&crate::Type>,
        ) -> Option<Result<crate::Value, String>> {
            match symbol { #(#calls)* _ => None }
        }
    }))
}
