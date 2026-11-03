//! Explicit wrapper-to-primitive mappings; the payload keeps its existing layout.

use super::*;
use proc_macro2::TokenStream as Tokens;
use syn::{Token, parse::Parse, parse::ParseStream};

pub(crate) struct Mapping {
    pub name: String,
    pub(crate) raw: Type,
    pub(crate) wrapper: Path,
}

struct Specification(Type, Path);

impl Parse for Specification {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let raw = input.parse()?;
        input.parse::<Token![,]>()?;
        Ok(Self(raw, input.parse()?))
    }
}

pub(crate) fn mapping(item: &ItemStruct) -> syn::Result<Option<Mapping>> {
    let mut markers = item
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("rils_primitive"));
    let Some(marker) = markers.next() else {
        return Ok(None);
    };
    if markers.next().is_some() {
        return Err(Error::new_spanned(marker, "duplicate primitive mapping"));
    }
    let Specification(raw, wrapper) = marker.parse_args()?;
    let name = raw.to_token_stream().to_string().replace(' ', "");
    let valid_type = matches!(
        rils_syntax::Type::from_primitive_name(&name),
        Some(
            rils_syntax::Type::Unit
                | rils_syntax::Type::Bool
                | rils_syntax::Type::Char
                | rils_syntax::Type::Integer(_)
                | rils_syntax::Type::Float(_)
        )
    );
    if !valid_type {
        return Err(Error::new_spanned(
            &raw,
            "primitive mapping requires a Copy primitive type",
        ));
    }
    if !item
        .attrs
        .iter()
        .any(|attr| attr.path().is_ident("rils_struct"))
        || item
            .attrs
            .iter()
            .any(|attr| attr.path().is_ident("rils_native"))
        || !item.generics.params.is_empty()
        || item.generics.where_clause.is_some()
        || !matches!(&item.fields, Fields::Unnamed(fields) if fields.unnamed.len() == 1
            && fields.unnamed[0].ty.to_token_stream().to_string() == raw.to_token_stream().to_string()
            && matches!(fields.unnamed[0].vis, syn::Visibility::Inherited))
    {
        return Err(Error::new_spanned(
            item,
            "primitive mapping requires a non-generic #[rils_struct] with one private field of the mapped type and no opaque mapping",
        ));
    }
    if wrapper
        .segments
        .iter()
        .any(|segment| !matches!(segment.arguments, PathArguments::None))
    {
        return Err(Error::new_spanned(
            &wrapper,
            "primitive wrapper requires a concrete Rust path",
        ));
    }
    Ok(Some(Mapping { name, raw, wrapper }))
}

pub(in crate::decl_rils) fn conversions(item: &ItemStruct, mapping: &Mapping) -> Vec<Item> {
    let wrapper = &item.ident;
    let raw = &mapping.raw;
    vec![
        syn::parse_quote! {
            impl From<#raw> for #wrapper {
                fn from(value: #raw) -> Self { Self(value) }
            }
        },
        syn::parse_quote! {
            impl From<#wrapper> for #raw {
                fn from(value: #wrapper) -> Self { value.0 }
            }
        },
    ]
}

pub(super) fn validate(definition: &Definition) -> syn::Result<()> {
    if mapping(&definition.item)?.is_none() {
        return Ok(());
    }
    if definition
        .path
        .segments
        .first()
        .is_none_or(|segment| segment.ident != "core")
    {
        return Err(Error::new_spanned(
            &definition.path,
            "primitive mappings belong to core",
        ));
    }
    for (method, _) in methods(definition) {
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
            || method.block.stmts.is_empty()
            || method
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("rils_return"))
            || !matches!(&method.sig.output, ReturnType::Type(_, ty)
                if matches!(ty.as_ref(), Type::Path(path) if path.path.is_ident("Self")))
        {
            return Err(Error::new_spanned(
                method,
                "primitive bridge requires a non-generic factory or owned receiver with a Rust body returning Self",
            ));
        }
        for argument in &method.sig.inputs {
            let FnArg::Typed(argument) = argument else {
                continue;
            };
            let name = argument.ty.to_token_stream().to_string().replace(' ', "");
            if name != "Self"
                && !matches!(
                    rils_syntax::Type::from_primitive_name(&name),
                    Some(
                        rils_syntax::Type::Unit
                            | rils_syntax::Type::Bool
                            | rils_syntax::Type::Char
                            | rils_syntax::Type::Integer(_)
                            | rils_syntax::Type::Float(_)
                    )
                )
            {
                return Err(Error::new_spanned(
                    argument,
                    "primitive argument requires Self or a Copy primitive",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/primitive_mapping.rs"]
mod tests;

fn methods(definition: &Definition) -> impl Iterator<Item = (&ImplItemFn, Option<&ItemImpl>)> {
    definition
        .methods
        .iter()
        .map(|method| (method, None))
        .chain(
            exported_trait_methods(definition)
                .map(|(method, implementation)| (method, Some(implementation))),
        )
}

pub(super) fn symbol(
    definition: &Definition,
    method: &ImplItemFn,
    implementation: Option<&ItemImpl>,
) -> String {
    let module = definition
        .path
        .to_token_stream()
        .to_string()
        .replace(' ', "");
    let method = &method.sig.ident;
    match implementation.and_then(|item| item.trait_.as_ref()) {
        Some((_, path, _)) => format!(
            "{module}::{}::{method}",
            path.segments.last().expect("trait path").ident
        ),
        None => format!("{module}::{method}"),
    }
}

pub(super) fn native_tokens(definition: &Definition) -> syn::Result<Option<Tokens>> {
    let Some(mapping) = mapping(&definition.item)? else {
        return Ok(None);
    };
    let raw = &mapping.raw;
    let wrapper = &mapping.wrapper;
    let name = &mapping.name;
    let mut symbols = Vec::new();
    let mut calls = Vec::new();
    let mut owned_symbols = Vec::new();
    let mut owned_calls = Vec::new();
    for (method, implementation) in methods(definition) {
        let symbol = symbol(definition, method, implementation);
        let method_name = &method.sig.ident;
        let arity = method.sig.inputs.len();
        let inputs = method.sig.inputs.iter().enumerate().map(|(index, argument)| {
            if matches!(argument, FnArg::Receiver(_)) || matches!(argument, FnArg::Typed(argument) if matches!(argument.ty.as_ref(), Type::Path(path) if path.path.is_ident("Self"))) {
                quote!(#wrapper::from(<#raw as crate::runtime_builtins::native_value::NativeValue>::from_value(&arguments[#index])?))
            } else {
                let FnArg::Typed(argument) = argument else { unreachable!() };
                let ty = &argument.ty;
                quote!(<#ty as crate::runtime_builtins::native_value::NativeValue>::from_value(&arguments[#index])?)
            }
        });
        let owner = match implementation.and_then(|item| item.trait_.as_ref()) {
            Some((_, path, _)) => quote!(<#wrapper as #path>),
            None => quote!(#wrapper),
        };
        let witness = method.sig.receiver().is_none().then(|| quote! {
            let ty = <#wrapper as crate::runtime_builtins::native_output::NativeOutput>::output_type();
            if expected != Some(&ty) {
                return Err(format!("{} expects result type {}, found {:?}", #symbol, ty, expected));
            }
        });
        let call = quote! {
            #symbol => Some((|| {
                if arguments.len() != #arity {
                    return Err(format!("{} expects {} arguments, found {}", #symbol, #arity, arguments.len()));
                }
                #witness
                crate::runtime_builtins::native_output::NativeOutput::into_value(#owner::#method_name(#(#inputs),*))
            })()),
        };
        if method.sig.receiver().is_some() {
            owned_symbols.push(symbol);
            owned_calls.push(call);
        } else {
            symbols.push(symbol);
            calls.push(call);
        }
    }
    let constructors = (!symbols.is_empty()).then(|| quote! {
        pub fn is_constructor_symbol(symbol: &str) -> bool { [#(#symbols),*].contains(&symbol) }
        pub fn call_constructor_symbol(symbol: &str, arguments: Vec<crate::Value>,
            _context: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>)
            -> Option<Result<crate::Value, String>> {
            match symbol { #(#calls)* _ => None }
        }
    });
    let owned = (!owned_symbols.is_empty()).then(|| {
        quote! {
            pub fn is_owned_symbol(symbol: &str) -> bool { [#(#owned_symbols),*].contains(&symbol) }
            pub fn call_owned_symbol(symbol: &str, arguments: Vec<crate::Value>,
                _context: &crate::runtime_builtins::NativeOwnedContext)
                -> Option<Result<crate::Value, String>> {
                match symbol { #(#owned_calls)* _ => None }
            }
        }
    });
    Ok(Some(quote! {
        impl crate::runtime_builtins::native_output::NativeOutput for #raw {
            fn output_type() -> crate::Type { crate::Type::from_primitive_name(#name).expect("declared primitive") }
            fn into_value(self) -> Result<crate::Value, String> {
                Ok(crate::runtime_builtins::native_value::NativeValue::into_value(self))
            }
        }
        impl crate::runtime_builtins::native_output::NativeOutput for #wrapper {
            fn output_type() -> crate::Type { <#raw as crate::runtime_builtins::native_output::NativeOutput>::output_type() }
            fn into_value(self) -> Result<crate::Value, String> {
                crate::runtime_builtins::native_output::NativeOutput::into_value(<#raw>::from(self))
            }
        }
        #constructors
        #owned
    }))
}
