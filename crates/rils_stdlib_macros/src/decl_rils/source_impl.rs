//! Declaration-owned implementations whose bodies execute as ordinary Rils.
//!
//! Rust already supplies the corresponding blanket implementations. Validate
//! their signatures and the declared bodies without emitting a conflicting impl.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{Error, FnArg, ImplItem, ItemImpl, Path, Type, fold::Fold};

mod body_scope;

pub(crate) fn is_source(item: &ItemImpl) -> syn::Result<bool> {
    let source_markers = item
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("rils_source_impl"))
        .collect::<Vec<_>>();
    let impl_markers = item
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("rils_impl"))
        .collect::<Vec<_>>();
    if !source_markers.is_empty() && !impl_markers.is_empty() {
        return Err(Error::new_spanned(
            source_markers[0],
            "cannot combine #[rils_source_impl] with #[rils_impl]",
        ));
    }
    if let Some(marker) = source_markers.first() {
        if source_markers.len() != 1 {
            return Err(Error::new_spanned(
                marker,
                "duplicate #[rils_source_impl] marker",
            ));
        }
        if !matches!(marker.meta, syn::Meta::Path(_)) {
            return Err(Error::new_spanned(
                marker,
                "#[rils_source_impl] does not accept arguments",
            ));
        }
        return Ok(true);
    }
    let Some(marker) = impl_markers.first() else {
        return Ok(false);
    };
    if impl_markers.len() != 1 {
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
    target_param: Option<syn::Ident>,
    explicit_source_marker: bool,
    pub(crate) id: String,
    pub(crate) module: String,
    pub(crate) source: String,
    pub(crate) method_docs: Vec<(String, String)>,
}

impl Definition {
    pub(crate) fn parse(module: &Path, item: &ItemImpl) -> syn::Result<Self> {
        if !is_source(item)? {
            return Err(Error::new_spanned(
                item,
                "expected #[rils_source_impl] or #[rils_impl] on a type parameter",
            ));
        }
        let explicit_source_marker = item
            .attrs
            .iter()
            .any(|attribute| attribute.path().is_ident("rils_source_impl"));
        let inherent = match &item.trait_ {
            Some((None, _, _)) => false,
            None if explicit_source_marker => true,
            _ => {
                return Err(Error::new_spanned(
                    item,
                    "source implementation requires a positive trait impl or #[rils_source_impl] inherent impl",
                ));
            }
        };
        if item.unsafety.is_some() || item.defaultness.is_some() {
            return Err(Error::new_spanned(
                item,
                "source implementation cannot be unsafe or specialized",
            ));
        }
        if let Some(attribute) = item.attrs.iter().find(|attribute| {
            !attribute.path().is_ident("doc")
                && !attribute.path().is_ident("rils_impl")
                && !attribute.path().is_ident("rils_source_impl")
        }) {
            return Err(Error::new_spanned(
                attribute,
                "unsupported source implementation attribute",
            ));
        }
        if item.generics.where_clause.is_some() {
            return Err(Error::new_spanned(
                &item.generics,
                "source implementation does not support where clauses",
            ));
        }
        let mut impl_param_names = Vec::new();
        for param in &item.generics.params {
            match param {
                syn::GenericParam::Type(parameter) => {
                    if parameter.default.is_some()
                        || !parameter.bounds.iter().all(|bound| {
                            matches!(bound,
                                syn::TypeParamBound::Trait(bound)
                                    if matches!(bound.modifier, syn::TraitBoundModifier::None)
                                        && bound.lifetimes.is_none())
                        })
                    {
                        return Err(Error::new_spanned(
                            parameter,
                            "source implementation type parameters support only positive inline trait bounds without defaults",
                        ));
                    }
                    impl_param_names.push(parameter.ident.to_string());
                }
                syn::GenericParam::Const(parameter) => {
                    if parameter.default.is_some()
                        || !matches!(&parameter.ty, Type::Path(ty) if ty.qself.is_none() && ty.path.is_ident("usize"))
                    {
                        return Err(Error::new_spanned(
                            parameter,
                            "source implementation const parameters must be `const N: usize` without defaults",
                        ));
                    }
                    impl_param_names.push(parameter.ident.to_string());
                }
                syn::GenericParam::Lifetime(lifetime) => {
                    return Err(Error::new_spanned(
                        lifetime,
                        "source implementation does not support lifetime parameters",
                    ));
                }
            }
        }
        let target_param = match item.self_ty.as_ref() {
            Type::Path(target)
                if target.qself.is_none()
                    && target.path.get_ident().is_some_and(|name| {
                        item.generics
                            .type_params()
                            .any(|parameter| parameter.ident == *name)
                    }) =>
            {
                target.path.get_ident().cloned()
            }
            _ => None,
        };
        if !explicit_source_marker && target_param.is_none() {
            return Err(Error::new_spanned(
                &item.self_ty,
                "source implementation target must be a type parameter",
            ));
        }
        for member in &item.items {
            match member {
                ImplItem::Type(associated)
                    if !inherent
                        && associated.generics.params.is_empty()
                        && associated.generics.where_clause.is_none() => {}
                ImplItem::Fn(method)
                    if method.sig.constness.is_none()
                        && method.sig.asyncness.is_none()
                        && method.sig.unsafety.is_none()
                        && method.sig.abi.is_none()
                        && method.sig.variadic.is_none()
                        && method.sig.generics.where_clause.is_none() => {}
                _ => {
                    return Err(Error::new_spanned(
                        member,
                        if inherent {
                            "inherent source implementation supports ordinary methods only"
                        } else {
                            "source implementation supports associated types and ordinary methods"
                        },
                    ));
                }
            }
            if let ImplItem::Fn(method) = member {
                let mut method_params = impl_param_names.clone();
                for param in &method.sig.generics.params {
                    match param {
                        syn::GenericParam::Type(parameter) => {
                            if parameter.default.is_some()
                                || !parameter.bounds.iter().all(|bound| {
                                    matches!(bound,
                                        syn::TypeParamBound::Trait(bound)
                                            if matches!(bound.modifier, syn::TraitBoundModifier::None)
                                                && bound.lifetimes.is_none())
                                })
                            {
                                return Err(Error::new_spanned(
                                    parameter,
                                    "source implementation method type parameters support only positive inline trait bounds without defaults",
                                ));
                            }
                            method_params.push(parameter.ident.to_string());
                        }
                        syn::GenericParam::Const(parameter) => {
                            if parameter.default.is_some()
                                || !matches!(&parameter.ty, Type::Path(ty) if ty.qself.is_none() && ty.path.is_ident("usize"))
                            {
                                return Err(Error::new_spanned(
                                    parameter,
                                    "source implementation method const parameters must be `const N: usize` without defaults",
                                ));
                            }
                            method_params.push(parameter.ident.to_string());
                        }
                        syn::GenericParam::Lifetime(lifetime) => {
                            return Err(Error::new_spanned(
                                lifetime,
                                "source implementation methods do not support lifetime parameters",
                            ));
                        }
                    }
                }
                if let Some(FnArg::Receiver(receiver)) = method.sig.inputs.first()
                    && receiver.colon_token.is_some()
                {
                    return Err(Error::new_spanned(
                        receiver,
                        "source implementation methods use Rust-style receivers without explicit `: Type`",
                    ));
                }
                body_scope::validate(method, &method_params)?;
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
        let mut method_docs = Vec::new();
        for member in &mut item.items {
            match member {
                ImplItem::Type(item) => item.attrs.clear(),
                ImplItem::Fn(item) => {
                    let docs = super::documentation(&item.attrs);
                    if !docs.is_empty() {
                        method_docs.push((item.sig.ident.to_string(), docs));
                    }
                    item.attrs.clear();
                    item.sig.inputs.pop_punct();
                }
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
            header
                .to_token_stream()
                .to_string()
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .collect::<String>()
        );
        Ok(Self {
            item,
            target_param,
            explicit_source_marker,
            id,
            module,
            source,
            method_docs,
        })
    }

    pub(crate) fn metadata(&self) -> TokenStream {
        let Self {
            id,
            module,
            source,
            method_docs,
            ..
        } = self;
        let doc_entries = method_docs
            .iter()
            .map(|(name, docs)| quote!((#name, #docs)));
        quote!(crate::BuiltinImplDeclaration { id: #id, module: #module, source: #source, method_docs: &[#(#doc_entries),*] })
    }

    pub(crate) fn rust_check(&self) -> syn::Result<TokenStream> {
        // Emit a Rust-side type check when the blanket impl directly mirrors a
        // single-parameter, owned-receiver Rust blanket impl (e.g. `IntoIterator for I`).
        // Multi-parameter blanket impls and `#[rils_source_impl]` templates referencing
        // Rils-only types/paths (such as `string` or `core::collections::Vec`) are validated
        // by `rils_syntax`, `body_scope`, and `rils_frontend::builtin_impls::validation`.
        let single_bounded_param = !self.explicit_source_marker
            && self.item.generics.params.len() == 1
            && self
                .item
                .generics
                .type_params()
                .next()
                .is_some_and(|p| !p.bounds.is_empty());
        let owned_non_generic_methods = self.item.items.iter().all(|item| match item {
            ImplItem::Fn(method) => {
                method.sig.generics.params.is_empty()
                    && matches!(method.sig.inputs.first(), Some(FnArg::Receiver(r)) if r.reference.is_none())
            }
            _ => true,
        });
        let (Some(target), true, true) = (
            self.target_param.as_ref(),
            single_bounded_param,
            owned_non_generic_methods,
        ) else {
            return Ok(quote! {
                #[allow(dead_code)]
                const _: () = {};
            });
        };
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
