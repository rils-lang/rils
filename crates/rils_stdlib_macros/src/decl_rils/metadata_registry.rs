//! Collect metadata from the same exported modules consumed by native bridges.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::{ToTokens, format_ident, quote};
use syn::{Item, ItemMod, Path, Token, parse::Parse, parse_macro_input};

use super::export_module::{self, NativeDeclaration};

struct Input(Vec<(Path, ItemMod)>);

struct Callback {
    trait_path: Path,
    method: syn::Ident,
    argument: syn::LitInt,
}

struct FixedCallback {
    trait_path: Path,
    method: syn::Ident,
    argument: Path,
}

impl Parse for FixedCallback {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let trait_path = input.parse()?;
        input.parse::<Token![,]>()?;
        let method = input.parse()?;
        input.parse::<Token![,]>()?;
        let argument = input.parse()?;
        if !input.is_empty() {
            return Err(input.error("unexpected fixed callback arguments"));
        }
        Ok(Self {
            trait_path,
            method,
            argument,
        })
    }
}

impl Parse for Callback {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let trait_path = input.parse()?;
        input.parse::<Token![,]>()?;
        let method = input.parse()?;
        input.parse::<Token![,]>()?;
        let argument = input.parse()?;
        if !input.is_empty() {
            return Err(input.error("unexpected callback arguments"));
        }
        Ok(Self {
            trait_path,
            method,
            argument,
        })
    }
}

fn receiver_callback(
    attribute: &syn::Attribute,
    attributes: &[syn::Attribute],
    signature: &syn::Signature,
    context: &str,
) -> syn::Result<(String, String, usize)> {
    if !attributes.iter().any(|attr| attr.path().is_ident(context)) {
        return Err(syn::Error::new_spanned(
            attribute,
            "receiver callback dependency requires a context handler",
        ));
    }
    let Callback {
        trait_path,
        method,
        argument,
    } = attribute.parse_args()?;
    let index = argument.base10_parse::<usize>()?;
    if index >= signature.inputs.len() {
        return Err(syn::Error::new_spanned(
            argument,
            "receiver callback argument index is out of bounds",
        ));
    }
    if !matches!(signature.inputs[index], syn::FnArg::Receiver(_)) {
        return Err(syn::Error::new_spanned(
            argument,
            "receiver callback argument must select the method receiver",
        ));
    }
    Ok((
        trait_path.to_token_stream().to_string().replace(' ', ""),
        method.to_string(),
        index,
    ))
}

impl Parse for Input {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let mut modules = Vec::new();
        while !input.is_empty() {
            let path = input.parse()?;
            input.parse::<Token![;]>()?;
            modules.push((path, input.parse()?));
        }
        Ok(Self(modules))
    }
}

pub(crate) fn expand(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as Input);
    collect(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn collect(input: Input) -> syn::Result<Tokens> {
    let mut modules = Vec::new();
    let mut groups = Vec::new();
    let mut trait_exports = Vec::new();
    let mut callbacks = Vec::new();
    let mut receiver_callbacks = Vec::new();
    let mut fixed_callbacks = Vec::new();
    let mut source_impls = Vec::new();
    let mut source_ids = std::collections::BTreeSet::new();
    let mut structural_targets = std::collections::BTreeSet::new();
    for (path, module) in input.0 {
        for item in &module.content.as_ref().expect("inline module").1 {
            if let Item::Struct(item) = item
                && let Some(target) = super::structure::structural_sequence_identity(item)?
                && !structural_targets.insert(target)
            {
                return Err(syn::Error::new_spanned(
                    item,
                    "overlapping structural sequence mappings",
                ));
            }
            if let Item::Impl(item) = item
                && super::source_impl::is_source(item)?
            {
                let declaration = super::source_impl::Definition::parse(&path, item)?;
                if !source_ids.insert(declaration.id.clone()) {
                    return Err(syn::Error::new_spanned(
                        item,
                        "duplicate source implementation declaration",
                    ));
                }
                source_impls.push(declaration.metadata());
            }
        }
        if super::primitive::contains_mapping(&module) {
            // Family declarations export their own primitive list and intrinsic
            // constants. Preserve that interface without enumerating primitives.
            let name = &path.segments.last().expect("module path").ident;
            modules.push(quote! {
                pub mod #name {
                    rils_stdlib_macros::decl_rils_metadata! { #path; #module }
                }
            });
            groups.push(quote!(#name::DECLARATIONS));
            continue;
        }
        for declaration in export_module::native_declarations(&path, &module)? {
            let name = format_ident!("__definition_{}", modules.len());
            let metadata = match declaration {
                NativeDeclaration::Type { path, module } => {
                    for item in &module.content.as_ref().expect("inline module").1 {
                        let Item::Impl(implementation) = item else {
                            continue;
                        };
                        for item in &implementation.items {
                            let syn::ImplItem::Fn(method) = item else {
                                continue;
                            };
                            for attribute in method
                                .attrs
                                .iter()
                                .filter(|attr| attr.path().is_ident("rils_callback_receiver"))
                            {
                                if !method
                                    .attrs
                                    .iter()
                                    .any(|attr| attr.path().is_ident("export_rils"))
                                {
                                    return Err(syn::Error::new_spanned(
                                        attribute,
                                        "receiver callback dependency requires an exported sequence method",
                                    ));
                                }
                                let (trait_path, callback_method, index) = receiver_callback(
                                    attribute,
                                    &method.attrs,
                                    &method.sig,
                                    "rils_sequence_context",
                                )?;
                                let symbol = format!(
                                    "{}::{}",
                                    path.to_token_stream().to_string().replace(' ', ""),
                                    method.sig.ident
                                );
                                receiver_callbacks
                                    .push(quote!((#symbol, #trait_path, #callback_method, #index)));
                            }
                            for attribute in method
                                .attrs
                                .iter()
                                .filter(|attr| attr.path().is_ident("rils_callback_fixed"))
                            {
                                if !method
                                    .attrs
                                    .iter()
                                    .any(|attr| attr.path().is_ident("rils_sequence_context"))
                                {
                                    return Err(syn::Error::new_spanned(
                                        attribute,
                                        "fixed callback dependency requires a sequence context handler",
                                    ));
                                }
                                let FixedCallback {
                                    trait_path,
                                    method: callback_method,
                                    argument,
                                } = attribute.parse_args()?;
                                let symbol = format!(
                                    "{}::{}",
                                    path.to_token_stream().to_string().replace(' ', ""),
                                    method.sig.ident
                                );
                                let trait_path =
                                    trait_path.to_token_stream().to_string().replace(' ', "");
                                let callback_method = callback_method.to_string();
                                let argument =
                                    argument.to_token_stream().to_string().replace(' ', "");
                                fixed_callbacks.push(
                                    quote!((#symbol, #trait_path, #callback_method, #argument)),
                                );
                            }
                        }
                    }
                    quote!(rils_stdlib_macros::decl_rils_metadata! { #path; #module })
                }
                NativeDeclaration::Function { path, function } => {
                    quote!(rils_stdlib_macros::decl_rils_function_metadata! { #path; #function })
                }
                NativeDeclaration::Trait { .. } => continue,
            };
            modules.push(quote!(mod #name { #metadata }));
            groups.push(quote!(&[#name::DECLARATION]));
        }
        for item in &module.content.as_ref().expect("inline module").1 {
            let Item::Trait(item) = item else { continue };
            if !item
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("rils_trait"))
            {
                continue;
            }
            let path = export_module::marker_path(&item.attrs, "rils_trait", &path, &item.ident)?;
            let module = path
                .segments
                .iter()
                .take(path.segments.len() - 1)
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>()
                .join("::");
            let exported = item.ident.to_string();
            for method in &item.items {
                let syn::TraitItem::Fn(method) = method else {
                    continue;
                };
                for attribute in method
                    .attrs
                    .iter()
                    .filter(|attr| attr.path().is_ident("rils_callback_receiver"))
                {
                    let (trait_path, callback_method, index) =
                        receiver_callback(attribute, &method.attrs, &method.sig, "rils_context")?;
                    let symbol = format!("{}::{}", item.ident, method.sig.ident);
                    receiver_callbacks
                        .push(quote!((#symbol, #trait_path, #callback_method, #index)));
                }
                for attribute in method
                    .attrs
                    .iter()
                    .filter(|attr| attr.path().is_ident("rils_callback"))
                {
                    if !method
                        .attrs
                        .iter()
                        .any(|attr| attr.path().is_ident("rils_context"))
                    {
                        return Err(syn::Error::new_spanned(
                            attribute,
                            "callback dependency requires a context handler",
                        ));
                    }
                    let Callback {
                        trait_path,
                        method: callback_method,
                        argument,
                    } = attribute.parse_args()?;
                    let index = argument.base10_parse::<usize>()?;
                    if index >= method.sig.inputs.len() {
                        return Err(syn::Error::new_spanned(
                            argument,
                            "callback argument index is out of bounds",
                        ));
                    }
                    if method.sig.generics.type_params().count() != 1 {
                        return Err(syn::Error::new_spanned(
                            attribute,
                            "callback dependency currently requires one method type parameter",
                        ));
                    }
                    let generic = &method.sig.generics.type_params().next().unwrap().ident;
                    let argument_type = match &method.sig.inputs[index] {
                        syn::FnArg::Typed(argument) => Some(argument.ty.as_ref()),
                        syn::FnArg::Receiver(_) => None,
                    };
                    let argument_type = match argument_type {
                        Some(syn::Type::Reference(reference)) => Some(reference.elem.as_ref()),
                        other => other,
                    };
                    if !matches!(argument_type, Some(syn::Type::Path(path)) if path.qself.is_none() && path.path.is_ident(generic))
                    {
                        return Err(syn::Error::new_spanned(
                            attribute,
                            "callback argument must be the method type parameter or a reference to it",
                        ));
                    }
                    let trait_path = trait_path.to_token_stream().to_string().replace(' ', "");
                    let callback_method = callback_method.to_string();
                    let symbol = format!("{}::{}", item.ident, method.sig.ident);
                    callbacks.push(quote!((#symbol, #trait_path, #callback_method, #index)));
                }
            }
            trait_exports.push(quote!((#module, #exported)));
            let name = format_ident!("__definition_{}", modules.len());
            modules.push(quote! {
                mod #name {
                    rils_stdlib_macros::decl_rils_trait_metadata! { #path; #item }
                }
            });
            groups.push(quote!(&[#name::DECLARATION]));
        }
    }
    Ok(quote! {
        #(#modules)*
        pub const DECLARATIONS: &[crate::BuiltinDeclaration] =
            crate::native_definitions::concat_declarations!(#(#groups),*);
        pub const TRAIT_EXPORTS: &[(&str, &str)] = &[#(#trait_exports),*];
        pub const CALLBACK_REQUIREMENTS: &[(&str, &str, &str, usize)] = &[#(#callbacks),*];
        pub const RECEIVER_CALLBACK_REQUIREMENTS: &[(&str, &str, &str, usize)] = &[#(#receiver_callbacks),*];
        pub const FIXED_CALLBACK_REQUIREMENTS: &[(&str, &str, &str, &str)] = &[#(#fixed_callbacks),*];
        pub const IMPL_DECLARATIONS: &[crate::BuiltinImplDeclaration] = &[#(#source_impls),*];
    })
}

#[cfg(test)]
#[path = "../../tests/unit/native_metadata_registry.rs"]
mod tests;
