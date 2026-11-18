//! Preserve invocation contracts independently of the erased bridge signature.
use proc_macro2::TokenStream;
use quote::quote;
use syn::{FnArg, Signature, TypeParamBound, WherePredicate};

#[cfg(test)]
#[path = "../../../../tests/unit/callback_requirements.rs"]
mod tests;

#[derive(Default)]
pub(crate) struct Requirements(Vec<(usize, String, syn::Ident)>);

impl Requirements {
    pub(crate) fn from_signature(signature: &Signature) -> Self {
        let mut requirements = Vec::new();
        for (index, argument) in signature
            .inputs
            .iter()
            .filter_map(|input| match input {
                FnArg::Typed(argument) => Some(argument),
                FnArg::Receiver(_) => None,
            })
            .enumerate()
        {
            let Some(name) = super::simple_name(&argument.ty) else {
                continue;
            };
            for predicate in signature
                .generics
                .where_clause
                .iter()
                .flat_map(|clause| &clause.predicates)
            {
                let WherePredicate::Type(predicate) = predicate else {
                    continue;
                };
                if super::simple_name(&predicate.bounded_ty) != Some(name) {
                    continue;
                }
                for bound in &predicate.bounds {
                    let TypeParamBound::Trait(bound) = bound else {
                        continue;
                    };
                    let Some(segment) = bound.path.segments.last() else {
                        continue;
                    };
                    if matches!(
                        segment.ident.to_string().as_str(),
                        "Fn" | "FnMut" | "FnOnce"
                    ) {
                        let parameter = match argument.pat.as_ref() {
                            syn::Pat::Ident(name) => name.ident.to_string(),
                            _ => name.to_string(),
                        };
                        requirements.push((index, parameter, segment.ident.clone()));
                    }
                }
            }
        }
        Self(requirements)
    }

    pub(crate) fn tokens(&self) -> TokenStream {
        let requirements = self.0.iter().map(|(index, _, name)| {
            let kind = match name.to_string().as_str() {
                "Fn" => quote!(Shared),
                "FnMut" => quote!(Mut),
                "FnOnce" => quote!(Once),
                _ => unreachable!("validated callable kind"),
            };
            quote!((#index, crate::CallableTraitKind::#kind))
        });
        quote!(&[#(#requirements),*])
    }

    pub(crate) fn documentation(&self, mut documentation: String) -> String {
        for (_, parameter, kind) in &self.0 {
            if !documentation.is_empty() {
                documentation.push('\n');
            }
            documentation.push_str(&format!(
                "Callback `{parameter}` requires `core::ops::{kind}`."
            ));
        }
        documentation
    }
}
