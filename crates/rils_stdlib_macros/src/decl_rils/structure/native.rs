//! Native call generation for exported struct methods.

use super::*;

pub(super) fn expand(path: Path, module: ItemMod) -> TokenStream {
    let result = cursor::Catalog::from_definition(&path, &module).and_then(|cursors| {
        Definition::parse(path, module).and_then(|definition| tokens(&definition, &cursors))
    });
    match result {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

fn tokens(
    definition: &Definition,
    cursors: &cursor::Catalog,
) -> syn::Result<proc_macro2::TokenStream> {
    registry_tokens(definition, cursors)?.ok_or_else(|| {
        Error::new_spanned(
            &definition.item,
            "exported native receiver has no value adapter; implement its conversion",
        )
    })
}

pub(super) fn registry_tokens(
    definition: &Definition,
    cursors: &cursor::Catalog,
) -> syn::Result<Option<proc_macro2::TokenStream>> {
    if let Some(context) = super::context_call::tokens(definition)? {
        let mut ordinary = definition.clone();
        ordinary.methods.retain(|method| {
            !method
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("rils_context"))
        });
        for implementation in &mut ordinary.exported_impls {
            implementation.items.retain(|item| {
                !matches!(item, ImplItem::Fn(method)
                if method.attrs.iter().any(|attr| attr.path().is_ident("rils_context")))
            });
        }
        ordinary
            .exported_impls
            .retain(|implementation| !implementation.items.is_empty());
        let rest = if ordinary.methods.is_empty() && ordinary.exported_impls.is_empty() {
            None
        } else {
            registry_tokens(&ordinary, cursors)?
        };
        return Ok(Some(quote!(#context #rest)));
    }
    if let Some(tokens) = super::instances::call_tokens(definition)? {
        return Ok(Some(tokens));
    }
    if let Some(tokens) = super::mapped_primitive::native_tokens(definition)? {
        return Ok(Some(tokens));
    }
    if let Some(tokens) = super::vector::tokens(definition, cursors) {
        return Ok(Some(tokens));
    }
    if let Some(tokens) = super::opaque_call::tokens(definition)? {
        return Ok(Some(tokens));
    }
    if let Some(tokens) = super::slot_call::tokens(definition)? {
        return Ok(Some(tokens));
    }
    super::cursor::tokens(definition)
}
