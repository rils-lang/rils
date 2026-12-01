//! Static size dependencies; independent of access visibility and child traversal.
use super::*;

pub(in crate::decl_rils) fn tokens(item: &ItemStruct) -> syn::Result<proc_macro2::TokenStream> {
    let markers = item
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("rils_layout"))
        .collect::<Vec<_>>();
    if markers.len() > 1 {
        return Err(Error::new_spanned(
            markers[1],
            "duplicate #[rils_layout] contract",
        ));
    }
    let automatic = storage::parameter(item)?.is_some()
        || opaque::parameter(item)?.is_some()
        || mapped_primitive::mapping(item)?.is_some();
    let instantiated = instances::specification(item)?.is_some();
    if let Some(marker) = markers.first() {
        let mode = marker.parse_args::<syn::Ident>()?;
        if mode != "independent" {
            return Err(Error::new_spanned(
                marker,
                "expected #[rils_layout(independent)]",
            ));
        }
        if !item
            .attrs
            .iter()
            .any(|attr| attr.path().is_ident("rils_struct"))
        {
            return Err(Error::new_spanned(
                marker,
                "#[rils_layout] requires #[rils_struct]",
            ));
        }
        if automatic || instantiated {
            return Err(Error::new_spanned(
                marker,
                "layout contract is already supplied by the native or storage mapping",
            ));
        }
        if !public_fields(item).is_empty() {
            return Err(Error::new_spanned(
                marker,
                "an independent native layout cannot expose inline fields",
            ));
        }
        return Ok(quote!(crate::BuiltinLayout::Independent));
    }
    if automatic {
        return Ok(quote!(crate::BuiltinLayout::Independent));
    }
    if !instantiated && matches!(item.fields, Fields::Unnamed(_)) {
        return Err(Error::new_spanned(
            item,
            "tuple native storage requires a storage/native mapping or #[rils_layout(independent)]",
        ));
    }
    // Named records and finite native instances use every declared field.
    // Visibility must not silently remove a size dependency.
    let parameters = storage::language_parameters(item)?
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    let fields = item
        .fields
        .iter()
        .map(|field| {
            let ty: Type = syn::parse_str(&rils_field_type(&field.ty)?)?;
            type_patterns::with_parameters(&ty, &parameters)
        })
        .collect::<syn::Result<Vec<_>>>()?;
    Ok(quote!(crate::BuiltinLayout::Inline(&[#(#fields),*])))
}

#[cfg(test)]
#[path = "../../../tests/unit/layout_contracts.rs"]
mod tests;
