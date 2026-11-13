//! Explicit cursor storage invokes exported Rust bodies over one execution backend.
use super::*;
use proc_macro2::TokenStream as Tokens;

mod catalog;
pub(crate) use catalog::Catalog;

pub(super) fn tokens(definition: &Definition) -> syn::Result<Option<Tokens>> {
    if storage::kind(&definition.item)? != Some(storage::Kind::Cursor) {
        return Ok(None);
    }
    let (_, wrapper) = storage::parameter(&definition.item)?.expect("cursor storage");
    let parameters = storage::language_parameters(&definition.item)?;
    let element = storage::element_type(&definition.item)?;
    let count = parameters.len();
    let item_type = layout::element_type(&element, &parameters)?;
    let (owner, _) =
        super::super::declaration_identity(&definition.path, &definition.item.ident.to_string());
    let module = &definition.path;
    let generics = parameters
        .iter()
        .map(|_| quote!(rils_value::DynamicValue))
        .collect::<Vec<_>>();
    let mut registrations = Vec::new();
    let mut calls = Vec::new();
    if !definition.methods.is_empty() {
        return Err(Error::new_spanned(
            &definition.item,
            "cursor storage currently exports trait methods only",
        ));
    }
    for (method, implementation) in exported_trait_methods(definition) {
        validate_method(method, implementation, &element)?;
        let name = &method.sig.ident;
        let (_, trait_path, _) = implementation.trait_.as_ref().expect("exported trait impl");
        let trait_name = &trait_path.segments.last().expect("trait path").ident;
        let key = format!("{trait_name}::{name}");
        let symbol = format!("{}::{name}", quote!(#module).to_string().replace(' ', ""));
        registrations.push(quote! {
            .register_method(#key, |call| {
                if !call.arguments().is_empty() {
                    return Err("cursor method expects no arguments".into());
                }
                call.receiver_mut::<crate::value::NativeCursor, _>(|cursor| {
                    let output = cursor.output_plan();
                    let mut receiver = #wrapper::<#(#generics,)* _>::with_storage(&mut *cursor);
                    let result = <#wrapper<#(#generics,)* _> as #trait_path>::#name(&mut receiver);
                    output.construct_native(result.transpose()?)
                })?
            })
        });
        calls.push(quote! {
            #symbol => Some(crate::runtime_builtins::cursor::call_registered(symbol, arguments)),
        });
    }
    if registrations.is_empty() {
        return Err(Error::new_spanned(
            &definition.item,
            "cursor storage requires an exported trait method",
        ));
    }
    Ok(Some(quote! {
        pub fn cursor_item_type(ty: &crate::Type) -> Option<crate::Type> {
            let crate::Type::Named { name, arguments } = ty else { return None; };
            (name == #owner && arguments.len() == #count).then(|| #item_type)
        }
        pub fn cursor_descriptor(ty: &crate::Type) -> Option<Result<std::rc::Rc<crate::value::NativeType>, String>> {
            cursor_item_type(ty)?;
            Some((|| {
                if !ty.is_concrete_type() {
                    return Err(format!("cursor storage requires a concrete type: {ty}"));
                }
                Ok(std::rc::Rc::new(
                    crate::value::NativeType::new::<crate::value::NativeCursor>(ty.clone())
                        .with_children::<crate::value::NativeCursor>()
                        #(#registrations)*
                ))
            })())
        }
        pub fn call_symbol(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
            match symbol { #(#calls)* _ => None }
        }
    }))
}

fn validate_method(
    method: &ImplItemFn,
    implementation: &ItemImpl,
    element: &Type,
) -> syn::Result<()> {
    let unsupported = || {
        Error::new_spanned(
            &method.sig,
            "cursor storage requires a mutable, argument-free trait method returning Option of its declared yielded type",
        )
    };
    if method.sig.inputs.len() != 1
        || !method.sig.generics.params.is_empty()
        || method.sig.generics.where_clause.is_some()
        || !method
            .sig
            .receiver()
            .is_some_and(|receiver| receiver.reference.is_some() && receiver.mutability.is_some())
    {
        return Err(unsupported());
    }
    let ReturnType::Type(_, output) = &method.sig.output else {
        return Err(unsupported());
    };
    let Type::Path(output) = normalize_trait_type(output, implementation)? else {
        return Err(unsupported());
    };
    let segment = output.path.segments.last().ok_or_else(unsupported)?;
    if output.qself.is_some() || segment.ident != "Option" {
        return Err(unsupported());
    }
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return Err(unsupported());
    };
    let mut arguments = arguments.args.iter();
    let Some(GenericArgument::Type(item)) = arguments.next() else {
        return Err(unsupported());
    };
    if arguments.next().is_some()
        || item.to_token_stream().to_string() != element.to_token_stream().to_string()
    {
        return Err(unsupported());
    }
    Ok(())
}

#[cfg(test)]
fn fixture_module() -> ItemMod {
    let file = syn::parse_file(include_str!("../../../tests/fixtures/cursor_storage.rs")).unwrap();
    file.items
        .into_iter()
        .find_map(|item| match item {
            Item::Mod(module) => Some(module),
            _ => None,
        })
        .unwrap()
}

#[cfg(test)]
pub(super) fn fixture_catalog() -> Catalog {
    Catalog::from_modules(&[(syn::parse_quote!(core::fixture), fixture_module())]).unwrap()
}

#[cfg(test)]
#[path = "../../../tests/unit/cursor_storage.rs"]
mod tests;
