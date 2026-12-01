//! Generate structural Rust output conversion in the declaration's own scope.
use quote::{format_ident, quote};
use syn::{Fields, Item, ItemMod, Path};

mod input;

pub(super) fn outputs(module: &ItemMod, path: &Path) -> syn::Result<Vec<Item>> {
    let items = &module.content.as_ref().expect("inline module").1;
    let mut output = input::inputs(module, path)?;
    for item in items {
        let (name, generics, fields) = match item {
            Item::Struct(item) if item.attrs.iter().any(|a| a.path().is_ident("rils_struct")) => {
                if item.attrs.iter().any(|a| a.path().is_ident("rils_native"))
                    || item
                        .fields
                        .iter()
                        .any(|f| !matches!(f.vis, syn::Visibility::Public(_)))
                    || matches!(item.fields, Fields::Unnamed(_))
                {
                    continue;
                }
                (&item.ident, &item.generics, Some(&item.fields))
            }
            Item::Enum(item) if item.attrs.iter().any(|a| a.path().is_ident("rils_enum")) => {
                (&item.ident, &item.generics, None)
            }
            _ => continue,
        };
        // Special storage representations can implement the same protocol next
        // to their declaration. Ordinary records and enums need no adapter.
        if items.iter().any(|item| matches!(item, Item::Impl(item)
            if item.trait_.as_ref().is_some_and(|(_, path, _)| path.segments.last().is_some_and(|s| s.ident == "NativeOutput"))
            && matches!(item.self_ty.as_ref(), syn::Type::Path(ty) if ty.path.segments.len() == 1 && ty.path.segments.last().is_some_and(|s| s.ident == *name))))
        { continue; }
        let type_name =
            super::declaration_identity(&syn::parse_quote!(#path::__value), &name.to_string()).0;
        let mut bounded = generics.clone();
        for parameter in bounded.type_params_mut() {
            parameter.bounds.push(syn::parse_quote!(
                ::rils_stdlib::native::bridge::NativeOutput
            ));
        }
        let (implementation, _, constraints) = bounded.split_for_impl();
        let (_, arguments, _) = generics.split_for_impl();
        let parameters = generics.type_params().map(|p| &p.ident);
        let mut prepares = Vec::new();
        let mut registrations = Vec::new();
        let mut layouts = Vec::new();
        let body = if let Some(fields) = fields {
            let names = fields
                .iter()
                .map(|f| f.ident.as_ref().expect("named field"))
                .collect::<Vec<_>>();
            let plans = fields
                .iter()
                .enumerate()
                .map(|(index, field)| {
                    let plan = format_ident!("plan_{index}");
                    let ty = &field.ty;
                    prepares.push(quote!(let #plan = context.plan::<#ty>()?;));
                    registrations.push(quote!(context.register::<#ty>()?;));
                    plan
                })
                .collect::<Vec<_>>();
            quote! {
                let values = vec![#(#plans.encode(value.#names)?),*];
                ::rils_stdlib::native::bridge::DynamicValue::record(layout, values)
            }
        } else {
            let Item::Enum(item) = item else {
                unreachable!()
            };
            let arms = item.variants.iter().enumerate().map(|(index, variant)| {
                let variant_name = &variant.ident;
                let bindings = (0..variant.fields.len()).map(|i| format_ident!("field_{i}")).collect::<Vec<_>>();
                let pattern = match &variant.fields {
                    Fields::Unit => quote!(Self::#variant_name),
                    Fields::Unnamed(_) => quote!(Self::#variant_name(#(#bindings),*)),
                    Fields::Named(fields) => {
                        let names = fields.named.iter().map(|f| &f.ident);
                        quote!(Self::#variant_name { #(#names: #bindings),* })
                    }
                };
                let plans = variant.fields.iter().enumerate().map(|(field_index, field)| {
                    let plan = format_ident!("plan_{index}_{field_index}");
                    let ty = &field.ty;
                    prepares.push(quote!(let #plan = context.plan::<#ty>()?;));
                    registrations.push(quote!(context.register::<#ty>()?;));
                    plan
                }).collect::<Vec<_>>();
                let child = format_ident!("variant_{index}");
                layouts.push(quote!(let #child = layout.variant_alternatives().and_then(|items| items.get(#index).cloned()).ok_or("native enum variant layout is unavailable")?;));
                let payload = if matches!(variant.fields, Fields::Unit) {
                    quote!(::rils_stdlib::native::bridge::DynamicValue::from_rust(#child.clone(), ())?)
                } else {
                    quote! {
                        ::rils_stdlib::native::bridge::DynamicValue::record(#child.clone(), vec![
                            #(#plans.encode(#bindings)?),*
                        ])?
                    }
                };
                quote! { #pattern => {
                    let payload = #payload;
                    ::rils_stdlib::native::bridge::DynamicValue::variant(layout, #index, payload)
                } }
            }).collect::<Vec<_>>();
            quote!(match value { #(#arms),* })
        };
        let tokens = quote! {
            impl #implementation ::rils_stdlib::native::bridge::NativeOutput for #name #arguments #constraints {
                fn register(context: &impl ::rils_stdlib::native::bridge::OutputContext) -> std::result::Result<(), std::string::String> {
                    #(#registrations)*
                    Ok(())
                }
                fn output_type() -> ::rils_stdlib::Type {
                    ::rils_stdlib::Type::Named { name: #type_name.into(), arguments: vec![#(<#parameters as ::rils_stdlib::native::bridge::NativeOutput>::output_type()),*] }
                }
                fn prepare(context: &impl ::rils_stdlib::native::bridge::OutputContext) -> std::result::Result<::rils_stdlib::native::bridge::OutputPlan<Self>, std::string::String> {
                    #(#prepares)*
                    let layout = context.layout(&Self::output_type())?;
                    #(#layouts)*
                    Ok(::rils_stdlib::native::bridge::OutputPlan::new(layout, move |value: Self, layout| { #body }))
                }
            }
        };
        output.push(syn::parse2(tokens)?);
    }
    Ok(output)
}
