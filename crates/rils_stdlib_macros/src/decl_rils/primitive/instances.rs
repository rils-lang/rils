//! Explicit instance selection for exported family trait implementations.

use super::{Definition, Mapping};
use syn::{Error, Ident, ItemImpl, Path, Token, punctuated::Punctuated};

#[cfg(test)]
#[path = "../../../tests/unit/primitive_instances.rs"]
mod tests;

pub(super) fn selection(item: &ItemImpl) -> syn::Result<Option<Vec<Ident>>> {
    let markers = item
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("rils_instances"))
        .collect::<Vec<_>>();
    let Some(marker) = markers.first() else {
        return Ok(None);
    };
    if markers.len() != 1 {
        return Err(Error::new_spanned(marker, "duplicate instance selection"));
    }
    if item.trait_.is_some() {
        if !item
            .attrs
            .iter()
            .any(|attr| attr.path().is_ident("rils_impl"))
        {
            return Err(Error::new_spanned(
                marker,
                "#[rils_instances(...)] requires an exported family trait impl",
            ));
        }
    } else if !item.items.iter().any(|member| {
        matches!(member, syn::ImplItem::Fn(method)
            if method.attrs.iter().any(|attr| attr.path().is_ident("export_rils")))
    }) {
        return Err(Error::new_spanned(
            marker,
            "#[rils_instances(...)] requires an exported family trait impl or #[export_rils] method",
        ));
    }
    let names = marker.parse_args_with(Punctuated::<Ident, Token![,]>::parse_terminated)?;
    if names.is_empty() {
        return Err(Error::new_spanned(
            marker,
            "instance selection cannot be empty",
        ));
    }
    Ok(Some(names.into_iter().collect()))
}

pub(super) fn validate(item: &ItemImpl, family: &[Mapping]) -> syn::Result<()> {
    if let Some(names) = selection(item)? {
        let mut seen = std::collections::BTreeSet::new();
        for name in names {
            if !family.iter().any(|mapping| mapping.primitive == name) {
                return Err(Error::new_spanned(
                    name,
                    "instance is not a member of this numeric family",
                ));
            }
            if !seen.insert(name.to_string()) {
                return Err(Error::new_spanned(name, "duplicate selected instance"));
            }
        }
    }
    Ok(())
}

pub(super) fn applies(item: &ItemImpl, mapping: &Mapping) -> bool {
    selection(item)
        .expect("validated instance selection")
        .is_none_or(|names| names.contains(&mapping.primitive))
}

impl Definition {
    pub(super) fn implementations<'a>(
        &'a self,
        mapping: &'a Mapping,
    ) -> impl Iterator<Item = &'a ItemImpl> {
        self.exported_impls
            .iter()
            .filter(|item| applies(item, mapping))
    }

    pub(super) fn traits_for(&self, mapping: &Mapping) -> Vec<Path> {
        self.traits
            .iter()
            .cloned()
            .chain(self.implementations(mapping).map(|item| {
                super::super::trait_impls::implementation_path(item)
                    .expect("validated trait implementation")
            }))
            .collect()
    }
}
