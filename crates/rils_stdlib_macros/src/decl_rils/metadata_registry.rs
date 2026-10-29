//! Collect metadata from the same exported modules consumed by native bridges.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::{format_ident, quote};
use syn::{Item, ItemMod, Path, Token, parse::Parse, parse_macro_input};

use super::export_module::{self, NativeDeclaration};

struct Input(Vec<(Path, ItemMod)>);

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
    for (path, module) in input.0 {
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
    })
}

#[cfg(test)]
#[path = "../../tests/unit/native_metadata_registry.rs"]
mod tests;
