//! Trait markers attached to native standard-library type definitions.

use std::collections::BTreeSet;

use quote::quote;
use syn::{
    Attribute, Error, GenericParam, Generics, Ident, ItemImpl, Path, Token, Type, TypeParamBound,
};

#[derive(Clone)]
pub(super) struct ConditionalImpl {
    pub trait_name: String,
    pub requirements: Vec<(String, String)>,
}

/// Retain concrete associated type bindings from an exported Rust impl.
pub(super) fn implementation_path(item: &ItemImpl) -> syn::Result<Path> {
    let (_, path, _) = item.trait_.as_ref().expect("trait impl");
    let segment = path.segments.last().expect("trait path");
    let mut path: Path = syn::parse_quote!(#segment);
    for member in &item.items {
        if let syn::ImplItem::Type(associated) = member {
            if !associated.generics.params.is_empty() || associated.generics.where_clause.is_some()
            {
                return Err(Error::new_spanned(
                    associated,
                    "generic associated types have no native mapping",
                ));
            }
            let name = &associated.ident;
            let ty = &associated.ty;
            crate::type_patterns::tokens(ty)?;
            let segment = path.segments.last_mut().unwrap();
            if matches!(segment.arguments, syn::PathArguments::None) {
                segment.arguments = syn::PathArguments::AngleBracketed(syn::parse_quote!(<>));
            }
            let syn::PathArguments::AngleBracketed(arguments) = &mut segment.arguments else {
                return Err(Error::new_spanned(segment, "expected trait type arguments"));
            };
            arguments.args.push(syn::parse_quote!(#name = #ty));
        }
    }
    Ok(path)
}

pub(super) fn tokens(
    type_name: &str,
    traits: &[Path],
    conditional: &[ConditionalImpl],
) -> proc_macro2::TokenStream {
    let entries = entries(type_name, traits, conditional);
    quote!(&[#(#entries),*])
}

pub(super) fn entries(
    type_name: &str,
    traits: &[Path],
    conditional: &[ConditionalImpl],
) -> Vec<proc_macro2::TokenStream> {
    let direct = traits.iter().map(|path| {
        let trait_name = path.segments[0].ident.to_string();
        let mut arguments = Vec::new();
        let mut associated = Vec::new();
        if let syn::PathArguments::AngleBracketed(values) = &path.segments[0].arguments {
            for value in &values.args {
                match value {
                    syn::GenericArgument::Type(ty) => arguments
                        .push(crate::type_patterns::tokens(ty).expect("validated trait argument")),
                    syn::GenericArgument::AssocType(item) => {
                        let name = item.ident.to_string();
                        let ty = crate::type_patterns::tokens(&item.ty)
                            .expect("validated associated type");
                        associated.push(quote!((#name, #ty)));
                    }
                    _ => unreachable!("validated trait marker"),
                }
            }
        }
        quote!(crate::BuiltinTraitImpl {
            type_name: #type_name,
            trait_name: #trait_name,
            trait_arguments: &[#(#arguments),*],
            associated_types: &[#(#associated),*],
            requirements: &[],
        })
    });
    let conditional = conditional.iter().map(|implementation| {
        let trait_name = &implementation.trait_name;
        let requirements = implementation
            .requirements
            .iter()
            .map(|(parameter, bound)| quote!((#parameter, #bound)));
        quote!(crate::BuiltinTraitImpl {
            type_name: #type_name,
            trait_name: #trait_name,
            trait_arguments: &[],
            associated_types: &[],
            requirements: &[#(#requirements),*],
        })
    });
    direct.chain(conditional).collect()
}

pub(super) fn parse_impl(
    item: &ItemImpl,
    target_name: &Ident,
    target_generics: &Generics,
    allow_custom: bool,
) -> syn::Result<Option<ConditionalImpl>> {
    let markers = item
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("rils_impl"))
        .collect::<Vec<_>>();
    let Some(marker) = markers.first() else {
        return Ok(None);
    };
    if markers.len() != 1 || !matches!(marker.meta, syn::Meta::Path(_)) {
        return Err(Error::new_spanned(
            marker,
            "use #[rils_impl] on a trait impl",
        ));
    }
    let Some((_, trait_path, _)) = &item.trait_ else {
        return Err(Error::new_spanned(
            item,
            "#[rils_impl] requires a trait impl",
        ));
    };
    let trait_name = trait_path
        .segments
        .last()
        .expect("trait path")
        .ident
        .to_string();
    if !allow_custom && !supported_trait(&trait_name) {
        return Err(Error::new_spanned(
            trait_path,
            "#[rils_impl] requires a supported Rils trait name",
        ));
    }
    let Type::Path(ty) = item.self_ty.as_ref() else {
        return Err(Error::new_spanned(
            &item.self_ty,
            "expected declared enum target",
        ));
    };
    if ty
        .path
        .segments
        .last()
        .is_none_or(|segment| segment.ident != *target_name)
    {
        return Err(Error::new_spanned(
            &item.self_ty,
            "trait impl must target the declared enum",
        ));
    }
    let expected = target_generics
        .type_params()
        .map(|param| param.ident.to_string())
        .collect::<Vec<_>>();
    let actual = item
        .generics
        .type_params()
        .map(|param| param.ident.to_string())
        .collect::<Vec<_>>();
    let Some(segment) = ty.path.segments.last() else {
        unreachable!()
    };
    let arguments = match &segment.arguments {
        syn::PathArguments::AngleBracketed(arguments) => arguments
            .args
            .iter()
            .map(|argument| match argument {
                syn::GenericArgument::Type(Type::Path(path)) => {
                    path.path.get_ident().map(ToString::to_string)
                }
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default(),
        syn::PathArguments::None => Vec::new(),
        _ => Vec::new(),
    };
    if expected.len() != actual.len() || arguments != actual {
        return Err(Error::new_spanned(
            &item.self_ty,
            "trait impl must cover every generic parameter of the declared enum",
        ));
    }
    let mut requirements = Vec::new();
    for parameter in &item.generics.params {
        let GenericParam::Type(parameter) = parameter else {
            return Err(Error::new_spanned(
                parameter,
                "only type parameters are supported",
            ));
        };
        for bound in &parameter.bounds {
            add_bound(
                &mut requirements,
                &parameter.ident.to_string(),
                bound,
                allow_custom,
            )?;
        }
    }
    if let Some(where_clause) = &item.generics.where_clause {
        for predicate in &where_clause.predicates {
            let syn::WherePredicate::Type(predicate) = predicate else {
                return Err(Error::new_spanned(
                    predicate,
                    "only type parameter bounds are supported",
                ));
            };
            let Type::Path(path) = &predicate.bounded_ty else {
                return Err(Error::new_spanned(
                    &predicate.bounded_ty,
                    "expected type parameter",
                ));
            };
            let Some(parameter) = path.path.get_ident() else {
                return Err(Error::new_spanned(path, "expected type parameter"));
            };
            for bound in &predicate.bounds {
                add_bound(
                    &mut requirements,
                    &parameter.to_string(),
                    bound,
                    allow_custom,
                )?;
            }
        }
    }
    if requirements
        .iter()
        .any(|(parameter, _)| !actual.contains(parameter))
    {
        return Err(Error::new_spanned(
            item,
            "trait bound must refer to a target type parameter",
        ));
    }
    Ok(Some(ConditionalImpl {
        trait_name,
        requirements,
    }))
}

fn add_bound(
    requirements: &mut Vec<(String, String)>,
    parameter: &str,
    bound: &TypeParamBound,
    allow_custom: bool,
) -> syn::Result<()> {
    let TypeParamBound::Trait(bound) = bound else {
        return Err(Error::new_spanned(bound, "expected trait bound"));
    };
    let name = bound.path.get_ident().ok_or_else(|| {
        Error::new_spanned(bound, "native trait bounds need a simple Rils trait name")
    })?;
    if !allow_custom && !supported_trait(&name.to_string()) {
        return Err(Error::new_spanned(bound, "unsupported native trait bound"));
    }
    requirements.push((parameter.to_owned(), name.to_string()));
    Ok(())
}

pub(crate) fn parse(attributes: &[Attribute]) -> syn::Result<Vec<Path>> {
    let mut names = BTreeSet::new();
    let mut traits = Vec::new();
    for attribute in attributes
        .iter()
        .filter(|attr| attr.path().is_ident("rils_impl"))
    {
        let paths = attribute
            .parse_args_with(syn::punctuated::Punctuated::<Path, Token![,]>::parse_terminated)?;
        if paths.is_empty() {
            return Err(Error::new_spanned(attribute, "expected a native trait"));
        }
        for path in paths {
            if path.segments.len() != 1 || !supported_trait(&path.segments[0].ident.to_string()) {
                return Err(Error::new_spanned(
                    &path,
                    "unsupported native trait binding",
                ));
            }
            if let syn::PathArguments::AngleBracketed(values) = &path.segments[0].arguments {
                let supported_add = path.segments[0].ident == "Add"
                    && values.args.len() == 1
                    && matches!(values.args.first(), Some(syn::GenericArgument::AssocType(item))
                        if item.ident == "Output" && matches!(&item.ty, Type::Path(ty) if ty.path.is_ident("Self")));
                if !supported_add {
                    return Err(Error::new_spanned(
                        &path,
                        "native generic trait markers currently support only Add<Output = Self>",
                    ));
                }
                for value in &values.args {
                    let ty = match value {
                        syn::GenericArgument::Type(ty) => ty,
                        syn::GenericArgument::AssocType(item) => &item.ty,
                        _ => {
                            return Err(Error::new_spanned(
                                value,
                                "expected a type argument or associated type",
                            ));
                        }
                    };
                    crate::type_patterns::tokens(ty)?;
                }
            } else if path.segments[0].ident == "Add" {
                return Err(Error::new_spanned(
                    &path,
                    "native Add requires an explicit Output = Self",
                ));
            }
            if !names.insert(path.segments[0].ident.to_string()) {
                return Err(Error::new_spanned(&path, "duplicate Rils trait"));
            }
            traits.push(path);
        }
    }
    if names.contains("Copy") && !names.contains("Clone") {
        return Err(Error::new_spanned(
            &traits[0],
            "Copy requires Clone in Rils; declare both traits",
        ));
    }
    Ok(traits)
}

pub(super) fn checks(ty: &syn::Type, traits: &[Path]) -> proc_macro2::TokenStream {
    let checks = traits.iter().map(|path| {
        let bound = match path.segments[0].ident.to_string().as_str() {
            "Clone" => quote!(::core::clone::Clone),
            "Copy" => quote!(::core::marker::Copy),
            "Default" => quote!(::core::default::Default),
            "Eq" => quote!(::core::cmp::Eq),
            "PartialEq" => quote!(::core::cmp::PartialEq),
            "PartialOrd" => quote!(::core::cmp::PartialOrd),
            "Ord" => quote!(::core::cmp::Ord),
            "Add" => quote!(::core::ops::Add<Output = T>),
            "Hash" => quote!(::core::hash::Hash),
            _ => unreachable!("validated native trait"),
        };
        quote! { fn assert_trait<T: #bound>() {} let _ = assert_trait::<#ty>; }
    });
    quote! { #(const _: () = { #checks };)* }
}

fn supported_trait(name: &str) -> bool {
    matches!(
        name,
        "Clone" | "Copy" | "Default" | "Eq" | "PartialEq" | "PartialOrd" | "Ord" | "Hash" | "Add"
    )
}

#[cfg(test)]
mod tests {
    use super::{parse, parse_impl};

    #[test]
    fn validates_supported_trait_markers() {
        let attrs = vec![syn::parse_quote!(#[rils_impl(Clone, Copy, Default, Eq, Hash)])];
        assert_eq!(parse(&attrs).unwrap().len(), 5);
        for attr in [
            syn::parse_quote!(#[rils_impl(Copy)]),
            syn::parse_quote!(#[rils_impl(Debug)]),
            syn::parse_quote!(#[rils_impl(Clone, Clone)]),
            syn::parse_quote!(#[rils_impl(Add<i32, Output = bool>)]),
        ] {
            assert!(parse(&[attr]).is_err());
        }
    }

    #[test]
    fn marked_impl_captures_generic_bounds() {
        let target: syn::ItemEnum = syn::parse_quote!(
            pub enum Result<T, E> {
                Ok(T),
                Err(E),
            }
        );
        let item = syn::parse_quote!(
            #[rils_impl]
            impl<T: Clone, E> Clone for Result<T, E>
            where
                E: Clone,
            {
                fn clone(&self) -> Self {
                    unreachable!()
                }
            }
        );
        let parsed = parse_impl(&item, &target.ident, &target.generics, false)
            .unwrap()
            .unwrap();
        assert_eq!(parsed.trait_name, "Clone");
        assert_eq!(
            parsed.requirements,
            [("T".into(), "Clone".into()), ("E".into(), "Clone".into())]
        );

        let wrong_target = syn::parse_quote!(
            #[rils_impl]
            impl<T: Clone, E: Clone> Clone for Result<T, i32> {
                fn clone(&self) -> Self {
                    unreachable!()
                }
            }
        );
        assert!(parse_impl(&wrong_target, &target.ident, &target.generics, false).is_err());
    }
}
