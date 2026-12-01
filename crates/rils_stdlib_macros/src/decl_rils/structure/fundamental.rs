//! Orphan-rule locality is declared independently of storage and layout.
use syn::{Error, ItemStruct, Meta};

pub(crate) fn declared(item: &ItemStruct) -> syn::Result<bool> {
    let markers = item
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("rils_fundamental"))
        .collect::<Vec<_>>();
    let Some(marker) = markers.first() else {
        return Ok(false);
    };
    if markers.len() != 1
        || !matches!(marker.meta, Meta::Path(_))
        || !item
            .attrs
            .iter()
            .any(|attr| attr.path().is_ident("rils_struct"))
        || super::storage::language_generics(item)?.params.len() != 1
        || super::storage::language_generics(item)?
            .type_params()
            .count()
            != 1
    {
        return Err(Error::new_spanned(
            marker,
            "#[rils_fundamental] requires one argument-free marker on a #[rils_struct] with exactly one language type parameter",
        ));
    }
    Ok(true)
}
