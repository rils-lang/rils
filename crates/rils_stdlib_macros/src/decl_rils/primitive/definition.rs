//! Parse and specialize the real Rust numeric implementation templates.

use super::{Definition, Mapping, storage};
use proc_macro::TokenStream;
use proc_macro2::{Group, TokenStream as Tokens, TokenTree};
use quote::{ToTokens, format_ident, quote};
use std::collections::BTreeSet;
use syn::{
    Error, Ident, ImplItem, Item, ItemImpl, ItemMod, Path, Token, Type,
    parse::{Parse, ParseStream, Parser},
};

impl Parse for Mapping {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        Ok(Self {
            primitive: input.parse()?,
        })
    }
}

impl Mapping {
    pub(super) fn variant(&self) -> Ident {
        let primitive = self.primitive.to_string();
        let mut chars = primitive.chars();
        let first = chars
            .next()
            .expect("validated integer primitive")
            .to_ascii_uppercase();
        format_ident!("{first}{}", chars.as_str())
    }
}

impl Definition {
    pub(super) fn parse(path: Path, module: ItemMod) -> syn::Result<Self> {
        let float = match path.to_token_stream().to_string().replace(' ', "").as_str() {
            "core::integer" => false,
            "core::float" => true,
            _ => {
                return Err(Error::new_spanned(
                    path,
                    "numeric family requires core::integer or core::float",
                ));
            }
        };
        let (_, items) = module
            .content
            .as_ref()
            .ok_or_else(|| Error::new_spanned(&module, "standard-library module must be inline"))?;
        let mut families = items.iter().filter_map(|item| match item {
            Item::Macro(item)
                if item.mac.path.is_ident("primitive_integer_family")
                    || item.mac.path.is_ident("primitive_float_family") =>
            {
                Some(item)
            }
            _ => None,
        });
        let item = families.next().expect("numeric family was detected");
        let traits = super::super::trait_impls::parse(&item.attrs)?;
        let expected_family = if float {
            "primitive_float_family"
        } else {
            "primitive_integer_family"
        };
        if !item.mac.path.is_ident(expected_family) {
            return Err(Error::new_spanned(
                item,
                format!("expected {expected_family}!"),
            ));
        }
        if families.next().is_some() {
            return Err(Error::new_spanned(
                &module,
                "expected exactly one integer family",
            ));
        }
        let family = syn::punctuated::Punctuated::<Mapping, Token![,]>::parse_terminated
            .parse2(item.mac.tokens.clone())?
            .into_iter()
            .collect::<Vec<_>>();
        if family.is_empty() {
            return Err(Error::new_spanned(item, "integer family cannot be empty"));
        }
        let mut primitive_names = BTreeSet::new();
        for entry in &family {
            let primitive = entry.primitive.to_string();
            let valid = if float {
                matches!(primitive.as_str(), "f32" | "f64")
            } else {
                matches!(
                    primitive.as_str(),
                    "i8" | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                )
            };
            if !valid {
                return Err(Error::new_spanned(
                    &entry.primitive,
                    "unexpected numeric primitive",
                ));
            }
            if !primitive_names.insert(primitive) {
                return Err(Error::new_spanned(
                    &entry.primitive,
                    "duplicate integer primitive",
                ));
            }
        }
        let mut methods = Vec::new();
        let mut exported_impls: Vec<ItemImpl> = Vec::new();
        let implementations = items.iter().filter_map(|item| match item {
            Item::Impl(item) => Some(item),
            _ => None,
        });
        for implementation in implementations {
            check_impl(implementation)?;
            super::instances::validate(implementation, &family)?;
            let selected_instances = super::instances::selection(implementation)?;
            let marked = super::super::trait_impls::parse_impl(
                implementation,
                &format_ident!("Number"),
                &syn::parse_quote!(<TNum>),
                true,
            )?;
            if let Some(parsed) = marked {
                let overlaps = |candidate: &ItemImpl| {
                    family.iter().any(|mapping| {
                        super::instances::applies(candidate, mapping)
                            && super::instances::applies(implementation, mapping)
                    })
                };
                if traits.iter().any(|path| {
                    path.segments
                        .last()
                        .is_some_and(|part| part.ident == parsed.trait_name)
                }) || exported_impls.iter().any(|candidate| {
                    candidate
                        .trait_
                        .as_ref()
                        .unwrap()
                        .1
                        .segments
                        .last()
                        .unwrap()
                        .ident
                        == parsed.trait_name
                        && overlaps(candidate)
                }) {
                    return Err(Error::new_spanned(
                        implementation,
                        "overlapping Rils trait implementation instances",
                    ));
                }
                super::super::trait_impls::implementation_path(implementation)?;
                super::trait_calls::validate(implementation)?;
                exported_impls.push(implementation.clone());
            }
            for member in &implementation.items {
                let ImplItem::Fn(method) = member else {
                    continue;
                };
                if method
                    .attrs
                    .iter()
                    .any(|attr| attr.path().is_ident("export_rils"))
                {
                    if implementation.trait_.is_some() {
                        return Err(Error::new_spanned(
                            method,
                            "use #[rils_impl] on the trait implementation",
                        ));
                    }
                    if method.block.stmts.is_empty() {
                        return Err(Error::new_spanned(
                            method,
                            "native method needs a Rust body",
                        ));
                    }
                    if !matches!(method.vis, syn::Visibility::Public(_)) {
                        return Err(Error::new_spanned(method, "exported method must be public"));
                    }
                    methods.push(super::ExportedMethod {
                        method: method.clone(),
                        instances: selected_instances.clone(),
                    });
                }
            }
        }
        if methods.is_empty() && exported_impls.is_empty() {
            return Err(Error::new_spanned(
                &module,
                "definition needs a #[export_rils] method",
            ));
        }
        Ok(Self {
            path,
            float,
            family,
            module,
            methods,
            traits,
            exported_impls,
        })
    }
}

fn check_impl(implementation: &ItemImpl) -> syn::Result<()> {
    let Type::Path(target) = implementation.self_ty.as_ref() else {
        return Err(Error::new_spanned(
            &implementation.self_ty,
            "expected Number<TNum> template",
        ));
    };
    let valid_target = target.path.segments.len() == 1
        && target.path.segments[0].ident == "Number"
        && matches!(&target.path.segments[0].arguments, syn::PathArguments::AngleBracketed(arguments)
            if arguments.args.len() == 1 && matches!(&arguments.args[0], syn::GenericArgument::Type(Type::Path(inner)) if inner.path.is_ident("TNum")));
    let valid_generic = implementation.generics.params.len() == 1
        && matches!(&implementation.generics.params[0], syn::GenericParam::Type(parameter) if parameter.ident == "TNum");
    if !valid_target || !valid_generic {
        return Err(Error::new_spanned(
            target,
            "numeric template must target Number<TNum> with one TNum type parameter",
        ));
    }
    Ok(())
}

pub(super) fn expand_definition(path: Path, module: ItemMod) -> TokenStream {
    let definition = match Definition::parse(path, module) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    let mut emitted = definition.module.clone();
    if let Some((_, items)) = &mut emitted.content {
        let templates = items
            .iter()
            .filter_map(|item| match item {
                Item::Impl(item) => Some(item.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        items.retain(|item| {
            !matches!(item, Item::Impl(_))
                && !matches!(item, Item::Macro(inner) if inner.mac.path.is_ident("primitive_integer_family") || inner.mac.path.is_ident("primitive_float_family"))
        });
        items.push(syn::parse_quote!(
            #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct Number<T>(pub T);
        ));
        items.push(syn::parse_quote!(
            impl<T> AsRef<T> for Number<T> {
                fn as_ref(&self) -> &T {
                    &self.0
                }
            }
        ));
        for mapping in &definition.family {
            let primitive = &mapping.primitive;
            items.push(storage::host_mapping(primitive));
            if std::env::var("CARGO_PKG_NAME").as_deref() == Ok("rils_stdlib") {
                items.extend(super::input::mappings(primitive));
                items.push(storage::output_mapping(primitive));
                items.push(storage::wrapper_output_mapping(primitive));
            }

            let inherent_methods = definition
                .methods
                .iter()
                .filter(|entry| entry.applies(mapping))
                .filter_map(|entry| super::super::sum::fallible::method(&entry.method));
            let trait_methods = definition
                .implementations(mapping)
                .flat_map(super::trait_calls::fallible_methods);
            for method in inherent_methods.chain(trait_methods) {
                let template: ItemImpl = syn::parse_quote! { impl<TNum> Number<TNum> { #method } };
                match specialize(&template, primitive) {
                    Ok(item) => items.push(Item::Impl(item)),
                    Err(error) => return error.into_compile_error().into(),
                }
            }
            for template in templates
                .iter()
                .filter(|item| super::instances::applies(item, mapping))
            {
                match specialize(template, primitive) {
                    Ok(item) => items.push(Item::Impl(item)),
                    Err(error) => return error.into_compile_error().into(),
                }
            }
        }
    }
    if !definition.float && std::env::var("CARGO_PKG_NAME").as_deref() == Ok("rils_stdlib") {
        emitted
            .content
            .as_mut()
            .expect("inline module")
            .1
            .push(super::input::integer_host(&definition));
    }
    let original = &definition.module;
    let path = &definition.path;
    let checks = definition.family.iter().map(|mapping| {
        let primitive = &mapping.primitive;
        let ty: Type = syn::parse_quote!(native::Number<#primitive>);
        super::super::trait_impls::checks(&ty, &definition.traits)
    });
    let name = if definition.float {
        format_ident!("float_definition")
    } else {
        format_ident!("integer_definition")
    };
    let integer_members = (!definition.float).then(|| {
        let members = definition.family.iter().map(|mapping| {
            let primitive = &mapping.primitive;
            let variant = mapping.variant();
            let native = format_ident!("native_{primitive}");
            quote! { (#variant, #primitive, #native) }
        });
        quote! {
            /// Expand a consumer for each concrete member of the standard integer family.
            #[macro_export]
            macro_rules! with_integer_primitives {
                ($emit:ident) => { $emit! { #(#members),* } };
            }
        }
    });
    quote! {
        #emitted
        #integer_members
        #(#checks)*
        #[macro_export]
        macro_rules! #name {
            ($emit:ident) => { $emit! { #path; #original } };
        }
    }
    .into()
}

pub(super) fn specialize(template: &ItemImpl, primitive: &Ident) -> syn::Result<ItemImpl> {
    let mut item = template.clone();
    let bounds = item
        .generics
        .type_params()
        .filter(|parameter| !parameter.bounds.is_empty())
        .map(|parameter| {
            let ident = &parameter.ident;
            let bounds = &parameter.bounds;
            syn::parse_quote!(#ident: #bounds)
        })
        .collect::<Vec<syn::WherePredicate>>();
    item.generics.params.clear();
    if !bounds.is_empty() {
        item.generics.make_where_clause().predicates.extend(bounds);
    }
    item.attrs.retain(|attr| {
        !attr.path().is_ident("rils_impl") && !attr.path().is_ident("rils_instances")
    });
    for member in &mut item.items {
        if let ImplItem::Fn(method) = member {
            method.attrs.retain(|attr| {
                !attr.path().is_ident("export_rils") && !attr.path().is_ident("constant")
            });
        }
    }
    syn::parse2(replace_ident(
        item.to_token_stream(),
        &format_ident!("TNum"),
        primitive,
    ))
}

pub(super) fn replace_ident(tokens: Tokens, from: &Ident, to: &Ident) -> Tokens {
    tokens
        .into_iter()
        .map(|token| match token {
            TokenTree::Ident(ident) if ident == *from => TokenTree::Ident(to.clone()),
            TokenTree::Group(group) => {
                let mut output =
                    Group::new(group.delimiter(), replace_ident(group.stream(), from, to));
                output.set_span(group.span());
                TokenTree::Group(output)
            }
            other => other,
        })
        .collect()
}
