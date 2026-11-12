//! Structural ownership conversion generated alongside the Rust declaration.
use quote::quote;
use syn::{Fields, Item, ItemMod, Path};

pub(super) fn inputs(module: &ItemMod, path: &Path) -> syn::Result<Vec<Item>> {
    let items = &module.content.as_ref().expect("inline module").1;
    let mut result = Vec::new();
    for item in items {
        let attributes = match item {
            Item::Struct(item) => &item.attrs,
            Item::Enum(item) => &item.attrs,
            _ => continue,
        };
        let Some(marker) = attributes.iter().find(|a| a.path().is_ident("rils_input")) else {
            continue;
        };
        if !matches!(marker.meta, syn::Meta::Path(_)) {
            return Err(syn::Error::new_spanned(
                marker,
                "#[rils_input] takes no arguments",
            ));
        }
        let (name, generics, body) = match item {
            Item::Struct(item) if item.attrs.iter().any(|a| a.path().is_ident("rils_struct")) => {
                if item.attrs.iter().any(|a| a.path().is_ident("rils_native"))
                    || item
                        .fields
                        .iter()
                        .any(|f| !matches!(f.vis, syn::Visibility::Public(_)))
                    || !matches!(item.fields, Fields::Named(_))
                {
                    return Err(syn::Error::new_spanned(
                        item,
                        "native input derivation requires public named fields; native storage mappings supply their own decoder",
                    ));
                }
                let check = field_check(&item.fields, quote!(value));
                let fields = item.fields.iter().enumerate().map(|(index, field)| {
                    let name = &field.ident;
                    let ty = &field.ty;
                    quote!(#name: <#ty as ::rils_stdlib::native::bridge::NativeInput>::decode(value.take_field(#index)?)?)
                });
                (
                    &item.ident,
                    &item.generics,
                    quote!(#check Ok(Self { #(#fields),* })),
                )
            }
            Item::Enum(item) if item.attrs.iter().any(|a| a.path().is_ident("rils_enum")) => {
                let arms = item.variants.iter().enumerate().map(|(index, variant)| {
                    let name = &variant.ident;
                    let fields = variant.fields.iter().enumerate().map(|(index, field)| {
                        let ty = &field.ty;
                        let value = quote!(<#ty as ::rils_stdlib::native::bridge::NativeInput>::decode(payload.take_field(#index)?)?);
                        if let Some(name) = &field.ident { quote!(#name: #value) } else { value }
                    });
                    let constructor = match &variant.fields {
                        Fields::Unit => quote!(Self::#name),
                        Fields::Unnamed(_) => quote!(Self::#name(#(#fields),*)),
                        Fields::Named(_) => quote!(Self::#name { #(#fields),* }),
                    };
                    let check = field_check(&variant.fields, quote!(payload));
                    let variant_name = name.to_string();
                    quote!(#index => {
                        if layout.variant_name(#index) != Some(#variant_name) { return Err("native enum variants differ from the declaration".into()); }
                        #check
                        Ok(#constructor)
                    })
                });
                (
                    &item.ident,
                    &item.generics,
                    quote! {
                        let layout = value.layout_handle();
                        let (index, mut payload) = value.take_active_payload()?.ok_or("native enum has no active payload")?;
                        match index { #(#arms,)* _ => Err("native enum tag is out of bounds".into()) }
                    },
                )
            }
            _ => {
                return Err(syn::Error::new_spanned(
                    item,
                    "#[rils_input] requires #[rils_struct] or #[rils_enum]",
                ));
            }
        };
        // A special storage representation supplies its decoder explicitly.
        if items.iter().any(|item| matches!(item, Item::Impl(item)
            if item.trait_.as_ref().is_some_and(|(_, path, _)| path.segments.last().is_some_and(|s| s.ident == "NativeInput"))
            && matches!(item.self_ty.as_ref(), syn::Type::Path(ty) if ty.path.segments.len() == 1 && ty.path.segments.last().is_some_and(|s| s.ident == *name)))) { continue; }
        let type_name = super::super::declaration_identity(
            &syn::parse_quote!(#path::__value),
            &name.to_string(),
        )
        .0;
        let mut bounded = generics.clone();
        for parameter in bounded.type_params_mut() {
            parameter.bounds.push(syn::parse_quote!(
                ::rils_stdlib::native::bridge::NativeInput
            ));
        }
        let (implementation, _, constraints) = bounded.split_for_impl();
        let (_, arguments, _) = generics.split_for_impl();
        let parameters = generics.type_params().map(|p| &p.ident);
        result.push(syn::parse2(quote! {
            impl #implementation ::rils_stdlib::native::bridge::NativeInput for #name #arguments #constraints {
                fn input_type() -> ::rils_stdlib::Type {
                    ::rils_stdlib::Type::Named { name: #type_name.into(), arguments: vec![#(<#parameters as ::rils_stdlib::native::bridge::NativeInput>::input_type()),*] }
                }
                fn decode(mut value: ::rils_stdlib::native::bridge::DynamicValue) -> std::result::Result<Self, std::string::String> {
                    ::rils_stdlib::native::bridge::check_input::<Self>(&value)?;
                    #body
                }
            }
        })?);
    }
    Ok(result)
}

fn field_check(fields: &Fields, value: proc_macro2::TokenStream) -> proc_macro2::TokenStream {
    if matches!(fields, Fields::Unit) {
        return quote!(if !#value.descriptor().is_rust_type::<()>() { return Err("unit variant requires unit storage".into()); });
    }
    let fields = fields.iter().enumerate().map(|(index, field)| {
        let name = field
            .ident
            .as_ref()
            .map_or_else(|| index.to_string(), ToString::to_string);
        let ty = &field.ty;
        quote!((#name, <#ty as ::rils_stdlib::native::bridge::NativeInput>::input_type()))
    });
    quote!(::rils_stdlib::native::bridge::check_input_fields(&#value, &[#(#fields),*])?;)
}
