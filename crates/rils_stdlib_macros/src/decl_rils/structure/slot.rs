//! One indirect value stored by an explicitly declared native wrapper.
use super::*;

pub(super) fn wrapper(item: &ItemStruct) -> syn::Result<Option<Path>> {
    if storage::kind(item)? != Some(storage::Kind::Slot) {
        return Ok(None);
    }
    Ok(storage::parameter(item)?.map(|(_, wrapper)| wrapper))
}

pub(super) fn erased_type(wrapper: &Path) -> proc_macro2::TokenStream {
    quote!(#wrapper<rils_value::DynamicValue, rils_value::DynamicSlot>)
}
