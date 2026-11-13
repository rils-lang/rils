//! Declaration-owned implementations whose bodies execute as ordinary Rils.
//!
//! Rust already supplies the corresponding blanket implementations. Validate
//! their signatures and the declared bodies without emitting a conflicting impl.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{Error, FnArg, ImplItem, ItemImpl, Path, Type, fold::Fold};

mod body_scope;

pub(crate) fn is_source(item: &ItemImpl) -> syn::Result<bool> {
    let markers = item
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("rils_impl"))
        .collect::<Vec<_>>();
    let Some(marker) = markers.first() else {
        return Ok(false);
    };
    if markers.len() != 1 {
        return Err(Error::new_spanned(marker, "duplicate #[rils_impl] marker"));
    }
    if !matches!(marker.meta, syn::Meta::Path(_)) {
        return Err(Error::new_spanned(
            marker,
            "#[rils_impl] does not accept arguments",
        ));
    }
    Ok(matches!(item.self_ty.as_ref(), Type::Path(target)
        if target.qself.is_none() && target.path.get_ident().is_some_and(|name|
            item.generics.type_params().any(|parameter| parameter.ident == *name))))
}

pub(crate) struct Definition {
    item: ItemImpl,
    target: syn::Ident,
    pub(crate) id: String,
    pub(crate) module: String,
    pub(crate) source: String,
}

impl Definition {
    pub(crate) fn parse(module: &Path, item: &ItemImpl) -> syn::Result<Self> {
        if !is_source(item)? {
            return Err(Error::new_spanned(
                item,
                "expected #[rils_impl] on a type parameter",
            ));
        }
        let Some((None, _, _)) = &item.trait_ else {
            return Err(Error::new_spanned(
                item,
                "source implementation requires a positive trait impl",
            ));
        };
        if item.unsafety.is_some() || item.defaultness.is_some() {
            return Err(Error::new_spanned(
                item,
                "source implementation cannot be unsafe or specialized",
            ));
        }
        if let Some(attribute) = item.attrs.iter().find(|attribute| {
            !attribute.path().is_ident("doc") && !attribute.path().is_ident("rils_impl")
        }) {
            return Err(Error::new_spanned(
                attribute,
                "unsupported source implementation attribute",
            ));
        }
        let Type::Path(target) = item.self_ty.as_ref() else {
            return Err(Error::new_spanned(
                &item.self_ty,
                "source implementation target must be a type parameter",
            ));
        };
        let target = target
            .path
            .get_ident()
            .filter(|_| target.qself.is_none())
            .ok_or_else(|| {
                Error::new_spanned(
                    target,
                    "source implementation target must be a type parameter",
                )
            })?;
        if item.generics.params.len() != 1
            || item.generics.where_clause.is_some()
            || !item.generics.type_params().any(|parameter| {
                parameter.ident == *target
                    && parameter.default.is_none()
                    && !parameter.bounds.is_empty()
                    && parameter.bounds.iter().all(|bound| {
                        matches!(bound,
                        syn::TypeParamBound::Trait(bound)
                            if matches!(bound.modifier, syn::TraitBoundModifier::None)
                                && bound.lifetimes.is_none())
                    })
            })
        {
            return Err(Error::new_spanned(
                &item.generics,
                "source implementation requires one type parameter with positive inline trait bounds",
            ));
        }
        for member in &item.items {
            match member {
                ImplItem::Type(associated)
                    if associated.generics.params.is_empty()
                        && associated.generics.where_clause.is_none() => {}
                ImplItem::Fn(method)
                    if method.sig.constness.is_none()
                        && method.sig.asyncness.is_none()
                        && method.sig.unsafety.is_none()
                        && method.sig.abi.is_none()
                        && method.sig.variadic.is_none()
                        && method.sig.generics.params.is_empty()
                        && method.sig.generics.where_clause.is_none() => {}
                _ => {
                    return Err(Error::new_spanned(
                        member,
                        "source implementation supports associated types and ordinary non-generic methods",
                    ));
                }
            }
            if let ImplItem::Fn(method) = member {
                if !matches!(method.sig.inputs.first(), Some(FnArg::Receiver(receiver))
                    if receiver.reference.is_none() && receiver.colon_token.is_none())
                {
                    return Err(Error::new_spanned(
                        &method.sig,
                        "source implementation methods require an owned self or mut self receiver",
                    ));
                }
                body_scope::validate(method, target)?;
            }
            let attributes = match member {
                ImplItem::Type(item) => &item.attrs,
                ImplItem::Fn(item) => &item.attrs,
                _ => unreachable!(),
            };
            if let Some(attribute) = attributes
                .iter()
                .find(|attribute| !attribute.path().is_ident("doc"))
            {
                return Err(Error::new_spanned(
                    attribute,
                    "source implementation members cannot use native bridge markers",
                ));
            }
        }
        let mut item = item.clone();
        item.attrs.clear();
        for member in &mut item.items {
            match member {
                ImplItem::Type(item) => item.attrs.clear(),
                ImplItem::Fn(item) => item.attrs.clear(),
                _ => unreachable!(),
            }
        }
        let source = item.to_token_stream().to_string();
        let tokens = rils_syntax::lex(&source).map_err(|error| {
            Error::new_spanned(
                &item,
                format!("invalid Rils implementation: {}", error.message),
            )
        })?;
        rils_syntax::parser::parse_builtin_declarations(tokens).map_err(|error| {
            Error::new_spanned(
                &item,
                format!("invalid Rils implementation: {}", error.message),
            )
        })?;
        let module = module.to_token_stream().to_string().replace(' ', "");
        let mut header = item.clone();
        header.items.clear();
        let id = format!(
            "{module}::{}",
            header.to_token_stream().to_string().replace(' ', "")
        );
        Ok(Self {
            item,
            target: target.clone(),
            id,
            module,
            source,
        })
    }

    pub(crate) fn metadata(&self) -> TokenStream {
        let Self {
            id, module, source, ..
        } = self;
        quote!(crate::BuiltinImplDeclaration { id: #id, module: #module, source: #source })
    }

    pub(crate) fn rust_check(&self) -> syn::Result<TokenStream> {
        let target = &self.target;
        let mut substitute = Receiver {
            target: target.clone(),
        };
        let generics = &self.item.generics;
        let trait_path = &self.item.trait_.as_ref().expect("validated trait").1;
        let mut associated_trait = trait_path.clone();
        let last = associated_trait.segments.last_mut().expect("trait path");
        let mut arguments = match &last.arguments {
            syn::PathArguments::None => syn::AngleBracketedGenericArguments {
                colon2_token: None,
                lt_token: Default::default(),
                args: Default::default(),
                gt_token: Default::default(),
            },
            syn::PathArguments::AngleBracketed(arguments) => arguments.clone(),
            _ => {
                return Err(Error::new_spanned(
                    last,
                    "unsupported source implementation trait arguments",
                ));
            }
        };
        for item in &self.item.items {
            if let ImplItem::Type(associated) = item {
                let name = &associated.ident;
                let ty = substitute.fold_type(associated.ty.clone());
                arguments.args.push(syn::parse_quote!(#name = #ty));
            }
        }
        if !arguments.args.is_empty() {
            last.arguments = syn::PathArguments::AngleBracketed(arguments);
        }
        let mut associated_generics = generics.clone();
        associated_generics
            .type_params_mut()
            .next()
            .expect("validated type parameter")
            .bounds
            .push(syn::parse_quote!(#associated_trait));
        let mut bodies = Vec::new();
        let mut signatures = Vec::new();
        for item in &self.item.items {
            let ImplItem::Fn(method) = item else { continue };
            let member = &method.sig.ident;
            let helper = format_ident!("__rils_body_{}", member);
            let mut signature = substitute.fold_signature(method.sig.clone());
            signature.ident = helper.clone();
            signature.generics = generics.clone();
            let mut argument_types = Vec::new();
            for input in &mut signature.inputs {
                if let FnArg::Receiver(receiver) = input {
                    let ty = receiver.ty.as_ref();
                    let mutable = receiver
                        .reference
                        .is_none()
                        .then_some(receiver.mutability)
                        .flatten();
                    *input = syn::parse_quote!(#mutable __rils_receiver: #ty);
                }
                let FnArg::Typed(argument) = input else {
                    unreachable!()
                };
                argument_types.push(argument.ty.clone());
            }
            let output = &signature.output;
            signatures.push(quote! {
                let _: fn(#(#argument_types),*) #output = <#target as #trait_path>::#member;
                let _: fn(#(#argument_types),*) #output = #helper::<#target>;
            });
            let body = substitute.fold_block(method.block.clone());
            bodies.push(quote!(#signature #body));
        }
        Ok(quote! {
            #[allow(dead_code)]
            const _: () = {
                fn __rils_associated #associated_generics () {}
                #(#bodies)*
                fn __rils_check #generics () {
                    __rils_associated::<#target>();
                    #(#signatures)*
                }
            };
        })
    }
}

struct Receiver {
    target: syn::Ident,
}

impl Fold for Receiver {
    fn fold_path(&mut self, mut path: Path) -> Path {
        let receiver = path.is_ident("self");
        if let Some(first) = path.segments.first_mut() {
            if first.ident == "Self" {
                first.ident = self.target.clone();
            } else if receiver {
                first.ident = format_ident!("__rils_receiver");
            }
        }
        syn::fold::fold_path(self, path)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/source_impl.rs"]
mod tests;
