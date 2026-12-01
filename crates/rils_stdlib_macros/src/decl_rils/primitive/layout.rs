//! Dynamic layouts and value conversions derived from a numeric family.

use super::Definition;
use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{ItemMod, Path};

pub(super) fn expand_layout(path: Path, module: ItemMod) -> TokenStream {
    let definition = match Definition::parse(path, module) {
        Ok(definition) => definition,
        Err(error) => return error.into_compile_error().into(),
    };
    let family = definition.family.iter().map(|mapping| {
        let copy = definition.traits_for(mapping).iter().any(|path| path.is_ident("Copy"));
        let primitive = &mapping.primitive;
        let native_constructor = format_ident!("native_{primitive}");
        let variant = mapping.variant();
        let type_token = if definition.float {
            quote!(crate::Type::Float(crate::FloatType::#variant))
        } else {
            quote!(crate::Type::Integer(crate::IntegerType::#variant))
        };
        let constructor = if copy {
            quote!(rils_value::DynamicLayout::copy_of::<#primitive>)
        } else {
            quote!(rils_value::DynamicLayout::of::<#primitive>)
        };
        let wrapper = if definition.float {
            quote!(rils_stdlib::stdlib::float::Number)
        } else {
            quote!(rils_stdlib::stdlib::integer::Number)
        };
        (
            quote!(#type_token => Some(#constructor(#type_token)),),
            quote! {
                #type_token => Some(
                    crate::runtime_builtins::input::copy::<#wrapper<#primitive>>(value)
                        .and_then(|number| rils_value::DynamicValue::from_rust(layout, number.0))
                ),
            },
            quote! {
                #type_token => Some(
                    value.into_rust::<#primitive>()
                        .map_err(|(_, message)| message)
                        .map(|number| crate::value::#native_constructor(number).into()),
                ),
            },
            quote!(#type_token),
        )
    }).collect::<Vec<_>>();
    let layout_variants = family.iter().map(|variants| &variants.0);
    let item_variants = family.iter().map(|variants| &variants.1);
    let field_value_variants = family.iter().map(|variants| &variants.2);
    let supported_types = family.iter().map(|variants| &variants.3);
    quote! {
        /// Select a declared codec without allocating a temporary layout.
        pub fn supports(ty: &crate::Type) -> bool {
            matches!(ty, #(#supported_types)|*)
        }

        pub fn layout(ty: &crate::Type) -> Option<std::rc::Rc<rils_value::DynamicLayout>> {
            match ty { #(#layout_variants)* _ => None }
        }

        pub fn option_item(
            value: &crate::Value,
            ty: &crate::Type,
            layout: std::rc::Rc<rils_value::DynamicLayout>,
        ) -> Option<Result<rils_value::DynamicValue, String>> {
            match ty { #(#item_variants)* _ => None }
        }

        pub fn field_value(
            value: rils_value::DynamicValue,
            ty: &crate::Type,
        ) -> Option<Result<crate::Value, String>> {
            match ty { #(#field_value_variants)* _ => None }
        }
    }
    .into()
}
