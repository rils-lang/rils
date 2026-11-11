//! Signature conversion glue derived from one numeric family member.
use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

pub(super) fn execution(primitive: &Ident, module: &Ident) -> TokenStream {
    let wrapper = quote!(rils_stdlib::stdlib::#module::Number<#primitive>);
    let input = quote!(super::copy_input::<#primitive>(value).map(Self));
    quote! {
        impl super::NativeInput for #wrapper {
            fn from_value(value: &crate::Value) -> Result<Self, String> { #input }
        }

        impl super::NativeInput for #primitive {
            fn from_value(value: &crate::Value) -> Result<Self, String> { super::copy_input::<Self>(value) }
        }

    }
}
