//! Input mappings generated inside the standard-library declaration.
use quote::{format_ident, quote};
use syn::{Ident, Item};

pub(super) fn mappings(primitive: &Ident) -> Vec<Item> {
    vec![
        syn::parse_quote! {
            impl crate::native::bridge::NativeInput for #primitive {
                fn input_type() -> crate::Type { <Self as crate::native::bridge::NativeOutput>::output_type() }
                fn decode(value: rils_value::DynamicValue) -> std::result::Result<Self, std::string::String> {
                    crate::native::bridge::check_input::<Self>(&value)?;
                    if value.descriptor().is_rust_type::<Self>() { value.into_rust::<Self>().map_err(|e| e.1) }
                    else { value.into_rust::<Number<Self>>().map(|value| value.0).map_err(|e| e.1) }
                }
            }
        },
        syn::parse_quote! {
            impl crate::native::bridge::NativeInput for Number<#primitive> {
                fn input_type() -> crate::Type { <#primitive as crate::native::bridge::NativeInput>::input_type() }
                fn decode(value: rils_value::DynamicValue) -> std::result::Result<Self, std::string::String> {
                    <#primitive as crate::native::bridge::NativeInput>::decode(value).map(Self)
                }
            }
        },
        syn::parse_quote! {
            impl crate::host_value::RilsHostType for Number<#primitive> {
                type Native = Self;
                fn from_native(value: Self) -> Self { value }
                fn as_native_ref(value: &Self) -> &Self { value }
                fn with_leaf_ref<R>(leaf: &rils_value::NativeLeafRef<'_>, callback: impl FnOnce(&Self) -> R) -> std::result::Result<R, std::string::String> {
                    let expected = <Self as crate::native::bridge::NativeInput>::input_type();
                    if leaf.rils_type() != &expected { return Err(format!("expected {expected}, found {}", leaf.rils_type())); }
                    if leaf.is_rust_type::<Self>() { leaf.with_rust(callback) }
                    else { <#primitive as crate::host_value::RilsHostType>::with_leaf_ref(leaf, |value| callback(&Self(*value))) }
                }
            }
        },
    ]
}

pub(super) fn integer_host(definition: &super::Definition) -> Item {
    let cases = definition.family.iter().map(|mapping| {
        let primitive = &mapping.primitive;
        let name = primitive.to_string();
        let variant = mapping.variant();
        let (kind, wide) = if name.starts_with('i') { (format_ident!("Signed"), quote!(i128)) } else { (format_ident!("Unsigned"), quote!(u128)) };
        quote!(crate::Type::Integer(rils_syntax::IntegerType::#variant) => <#primitive as crate::host_value::RilsHostType>::with_leaf_ref(leaf, |value| callback(&Self::#kind(*value as #wide, #name))),)
    });
    syn::parse_quote! {
        impl crate::host_value::RilsHostType for super::Integer {
            type Native = Self;
            fn from_native(value: Self) -> Self { value }
            fn as_native_ref(value: &Self) -> &Self { value }
            fn with_leaf_ref<R>(leaf: &rils_value::NativeLeafRef<'_>, callback: impl FnOnce(&Self) -> R) -> std::result::Result<R, std::string::String> {
                match leaf.rils_type() { #(#cases)* actual => Err(format!("expected an integer, found {actual}")) }
            }
        }
    }
}
