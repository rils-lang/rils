//! Dynamic layouts and value conversions derived from a numeric family.

use super::Definition;
use proc_macro::TokenStream;
use quote::quote;
use syn::{ItemMod, Path};

pub(super) fn expand_layout(path: Path, module: ItemMod) -> TokenStream {
    let definition = match Definition::parse(path, module) {
        Ok(definition) => definition,
        Err(error) => return error.into_compile_error().into(),
    };
    let copy = definition
        .traits
        .iter()
        .any(|trait_path| trait_path.is_ident("Copy"));
    let family = definition.family.iter().map(|mapping| {
        let primitive = &mapping.primitive;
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
                    <#wrapper<#primitive> as crate::numeric::native::NativeInput>::from_value(value)
                        .and_then(|number| rils_value::DynamicValue::from_rust(layout, number.0))
                ),
            },
            quote! {
                #type_token => Some(
                    value.into_rust::<#primitive>()
                        .map_err(|(_, message)| message)
                        .and_then(|number| {
                            <#wrapper<#primitive> as crate::numeric::native::NativeOutput>::into_value(
                                #wrapper(number)
                            )
                        }),
                ),
            },
        )
    }).collect::<Vec<_>>();
    let layout_variants = family.iter().map(|variants| &variants.0);
    let item_variants = family.iter().map(|variants| &variants.1);
    let field_value_variants = family.iter().map(|variants| &variants.2);
    quote! {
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
