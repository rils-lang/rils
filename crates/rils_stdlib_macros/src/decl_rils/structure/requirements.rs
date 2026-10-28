//! Project Rust and explicit backend constraints into language method declarations.
use super::*;
use syn::{Generics, Token, TypeParamBound, WherePredicate, punctuated::Punctuated};

/// Each method retains its own owner bounds instead of inheriting the union of
/// every exported method's requirements. Rust backend constraints stay private.
pub(super) fn project(
    item: &ItemStruct,
    implementation: &ItemImpl,
    method: &mut ImplItemFn,
) -> syn::Result<Generics> {
    let backend = storage::parameter(item)?.map(|(name, _)| name);
    let mut owner = storage::language_generics(item)?;
    for parameter in owner.type_params_mut() {
        parameter.bounds.clear();
        parameter.default = None;
    }
    let mut predicates = collect_predicates(&item.generics);
    predicates.extend(collect_predicates(&implementation.generics));
    predicates.extend(collect_predicates(&method.sig.generics));
    let explicit = predicates_from_attributes(&implementation.attrs, backend.is_some())?
        .into_iter()
        .chain(predicates_from_attributes(
            &method.attrs,
            backend.is_some(),
        )?);
    for predicate in explicit {
        if backend
            .as_ref()
            .is_some_and(|backend| storage::mentions(predicate.to_token_stream(), backend))
        {
            return Err(Error::new_spanned(
                predicate,
                "explicit language requirements cannot name the storage backend",
            ));
        }
        predicates.push(predicate);
    }
    for parameter in method.sig.generics.type_params_mut() {
        parameter.bounds.clear();
    }
    owner.where_clause = None;
    method.sig.generics.where_clause = None;
    for predicate in predicates {
        let WherePredicate::Type(predicate) = predicate else {
            return Err(Error::new_spanned(
                predicate,
                "exported requirements must constrain a type parameter",
            ));
        };
        let Type::Path(path) = &predicate.bounded_ty else {
            return Err(Error::new_spanned(
                predicate,
                "exported requirements must constrain a type parameter",
            ));
        };
        let Some(name) = path.path.get_ident() else {
            return Err(Error::new_spanned(
                path,
                "exported requirements must constrain a type parameter",
            ));
        };
        if backend.as_ref() == Some(name) {
            continue;
        }
        let parameter = owner
            .type_params_mut()
            .chain(method.sig.generics.type_params_mut())
            .find(|parameter| parameter.ident == *name)
            .ok_or_else(|| {
                Error::new_spanned(
                    name,
                    "requirement names an undeclared language type parameter",
                )
            })?;
        for bound in predicate.bounds {
            // Rust's erased storage may require 'static; it does not extend the
            // lexical lifetime of any reference carried by the language value.
            if matches!(&bound, TypeParamBound::Lifetime(lifetime) if lifetime.ident == "static") {
                continue;
            }
            let TypeParamBound::Trait(trait_bound) = &bound else {
                return Err(Error::new_spanned(
                    bound,
                    "unsupported exported trait requirement",
                ));
            };
            if trait_bound.lifetimes.is_some()
                || !matches!(trait_bound.modifier, syn::TraitBoundModifier::None)
            {
                return Err(Error::new_spanned(
                    bound,
                    "exported trait requirements cannot be higher-ranked or optional",
                ));
            }
            if backend
                .as_ref()
                .is_some_and(|backend| storage::mentions(bound.to_token_stream(), backend))
            {
                return Err(Error::new_spanned(
                    bound,
                    "storage backend cannot appear in a language requirement",
                ));
            }
            if !parameter.bounds.iter().any(|existing| {
                existing.to_token_stream().to_string() == bound.to_token_stream().to_string()
            }) {
                parameter.bounds.push(bound);
            }
        }
    }
    Ok(owner)
}

fn collect_predicates(generics: &Generics) -> Vec<WherePredicate> {
    let mut result = Vec::new();
    for parameter in generics.type_params() {
        if !parameter.bounds.is_empty() {
            let name = &parameter.ident;
            let bounds = &parameter.bounds;
            result.push(syn::parse_quote!(#name: #bounds));
        }
    }
    if let Some(clause) = &generics.where_clause {
        result.extend(clause.predicates.iter().cloned());
    }
    result
}

fn predicates_from_attributes(
    attrs: &[syn::Attribute],
    allowed: bool,
) -> syn::Result<Vec<WherePredicate>> {
    let mut result = Vec::new();
    for attr in attrs
        .iter()
        .filter(|attr| attr.path().is_ident("rils_where"))
    {
        if !allowed {
            return Err(Error::new_spanned(
                attr,
                "#[rils_where] requires a storage-backed exported method or impl",
            ));
        }
        let predicates =
            attr.parse_args_with(Punctuated::<WherePredicate, Token![,]>::parse_terminated)?;
        if predicates.is_empty() {
            return Err(Error::new_spanned(
                attr,
                "#[rils_where] requires language trait bounds",
            ));
        }
        result.extend(predicates);
    }
    Ok(result)
}

#[cfg(test)]
#[path = "../../../tests/unit/method_requirements.rs"]
mod tests;
