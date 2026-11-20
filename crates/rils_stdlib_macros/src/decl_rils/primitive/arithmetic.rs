//! Typed dispatch and conversions derived from a primitive family.
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use super::{Definition, Mapping};

fn kind(mapping: &Mapping, float: bool) -> TokenStream {
    let variant = mapping.variant();
    if float {
        quote!(crate::FloatType::#variant)
    } else {
        quote!(crate::IntegerType::#variant)
    }
}

pub(super) fn dispatch(definition: &Definition) -> TokenStream {
    let float = definition.float;
    let module = if float {
        format_ident!("float")
    } else {
        format_ident!("integer")
    };
    let kind_type = if float {
        quote!(crate::FloatType)
    } else {
        quote!(crate::IntegerType)
    };
    let binary = definition.family.iter().map(|mapping| {
        let primitive = &mapping.primitive;
        let kind = kind(mapping, float);
        let constructor = format_ident!("native_{primitive}");
        quote!(#kind => crate::numeric::operators::binary::<rils_stdlib::stdlib::#module::Number<#primitive>>(
            left, operator, right, |value| #constructor(value.0),
        ),)
    });
    let conversion = if float {
        quote!()
    } else {
        integer_conversion(definition)
    };
    quote! {
        pub fn binary(kind: #kind_type, left: &crate::Value, operator: crate::ast::BinaryOp, right: &crate::Value) -> Result<crate::Value, String> {
            match kind { #(#binary)* }
        }
        #conversion
    }
}

fn integer_conversion(definition: &Definition) -> TokenStream {
    let targets = definition.family.iter().map(|mapping| {
        let primitive = &mapping.primitive;
        let kind = kind(mapping, false);
        let constructor = format_ident!("native_{primitive}");
        quote! {
            #kind => match source {
                Integer::Signed(value, _) => #primitive::try_from(*value).map_err(|_| ()),
                Integer::Unsigned(value, _) => #primitive::try_from(*value).map_err(|_| ()),
            }.map(|value| crate::Value::from(#constructor(value))),
        }
    });
    quote! {
        pub fn convert_integer(source: &rils_stdlib::stdlib::integer::Integer, target: crate::IntegerType) -> Result<crate::Value, ()> {
            use rils_stdlib::stdlib::integer::Integer;
            match target { #(#targets)* }
        }
    }
}
