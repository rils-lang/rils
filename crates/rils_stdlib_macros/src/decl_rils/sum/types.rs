//! Rust signature aliases remain in the declaration's original name scope.
use quote::{format_ident, quote};
use syn::{
    FnArg, GenericArgument, ImplItemFn, ItemEnum, PathArguments, ReturnType, Type, fold::Fold,
};

use super::super::{Definition, Tokens};

pub(super) fn module_name(item: &ItemEnum) -> syn::Ident {
    format_ident!("__rils_bound_{}", item.ident.to_string().to_lowercase())
}

pub(super) fn module_path(definition: &Definition) -> Tokens {
    let segments = definition
        .module
        .segments
        .iter()
        .skip(1)
        .take(definition.module.segments.len().saturating_sub(2));
    let name = module_name(&definition.item);
    quote!(::rils_stdlib::stdlib::#(#segments::)*#name)
}

pub(super) fn contains_parameter(ty: &Type, names: &[String]) -> bool {
    struct Find<'a> {
        names: &'a [String],
        found: bool,
    }
    impl Fold for Find<'_> {
        fn fold_type(&mut self, ty: Type) -> Type {
            if matches!(&ty, Type::Path(path) if path.path.is_ident("Self") || self.names.iter().any(|name| path.path.is_ident(name)))
            {
                self.found = true;
            }
            syn::fold::fold_type(self, ty)
        }
    }
    let mut find = Find {
        names,
        found: false,
    };
    find.fold_type(ty.clone());
    find.found
}

fn parameters(item: &ItemEnum, method: Option<&ImplItemFn>) -> Vec<String> {
    item.generics
        .type_params()
        .chain(
            method
                .into_iter()
                .flat_map(|m| m.sig.generics.type_params()),
        )
        .map(|parameter| parameter.ident.to_string())
        .collect()
}

fn mapped_type(item: &ItemEnum, method: Option<&ImplItemFn>, ty: &Type) -> Type {
    struct Map<'a> {
        owner: &'a ItemEnum,
        names: Vec<String>,
    }
    impl Fold for Map<'_> {
        fn fold_type(&mut self, ty: Type) -> Type {
            if let Type::Path(path) = &ty {
                if self.names.iter().any(|name| path.path.is_ident(name)) {
                    return syn::parse_quote!(__Carrier);
                }
                if path.path.is_ident("Self") {
                    let owner = &self.owner.ident;
                    let args = self.owner.generics.type_params().map(|_| quote!(__Carrier));
                    return if self.owner.generics.type_params().next().is_none() {
                        syn::parse_quote!(#owner)
                    } else {
                        syn::parse_quote!(#owner<#(#args),*>)
                    };
                }
            }
            syn::fold::fold_type(self, ty)
        }
    }
    Map {
        owner: item,
        names: parameters(item, method),
    }
    .fold_type(ty.clone())
}

pub(super) fn alias_use(
    definition: &Definition,
    method: Option<&ImplItemFn>,
    name: &syn::Ident,
    ty: &Type,
) -> Tokens {
    let module = module_path(definition);
    let path = if let Some(method) = method {
        let method = &method.sig.ident;
        quote!(#module::#method::#name)
    } else {
        quote!(#module::#name)
    };
    if contains_parameter(ty, &parameters(&definition.item, method))
        && (!matches!(ty, Type::Path(path) if path.path.is_ident("Self"))
            || definition.item.generics.type_params().next().is_some())
    {
        quote!(#path<crate::Value>)
    } else {
        path
    }
}

fn alias(item: &ItemEnum, method: Option<&ImplItemFn>, name: syn::Ident, ty: &Type) -> Tokens {
    let mapped = mapped_type(item, method, ty);
    let generic = contains_parameter(&mapped, &["__Carrier".into()]);
    if generic {
        quote!(pub type #name<__Carrier> = #mapped;)
    } else {
        quote!(pub type #name = #mapped;)
    }
}

pub(super) fn aliases(definition: &Definition) -> syn::Result<Tokens> {
    let item = &definition.item;
    let name = module_name(item);
    let owned = alias(item, None, format_ident!("Owned"), &syn::parse_quote!(Self));
    let mut methods = Vec::new();
    for method in &definition.methods {
        let method_name = &method.sig.ident;
        let output = match &method.sig.output {
            ReturnType::Default => syn::parse_quote!(()),
            ReturnType::Type(_, ty) => *ty.clone(),
        };
        let mut entries = vec![alias(item, Some(method), format_ident!("Output"), &output)];
        for (index, input) in method.sig.inputs.iter().skip(1).enumerate() {
            let FnArg::Typed(input) = input else {
                unreachable!()
            };
            if let Type::BareFn(callback) = input.ty.as_ref() {
                for (position, input) in callback.inputs.iter().enumerate() {
                    let ty = match &input.ty {
                        Type::Reference(reference) => reference.elem.as_ref(),
                        ty => ty,
                    };
                    entries.push(alias(
                        item,
                        Some(method),
                        format_ident!("Callback{index}Input{position}"),
                        ty,
                    ));
                }
                let output = match &callback.output {
                    ReturnType::Default => syn::parse_quote!(()),
                    ReturnType::Type(_, ty) => *ty.clone(),
                };
                entries.push(alias(
                    item,
                    Some(method),
                    format_ident!("Callback{index}Output"),
                    &output,
                ));
            } else if !super::owned::is_str_ref(&input.ty) {
                entries.push(alias(
                    item,
                    Some(method),
                    format_ident!("Argument{index}"),
                    &input.ty,
                ));
            }
        }
        methods.push(quote!(pub mod #method_name { use super::*; #(#entries)* }));
    }
    let mut factories = Vec::new();
    for factory in &definition.factories {
        let trait_path = &factory.trait_path;
        for method in &factory.methods {
            let method_name = &method.sig.ident;
            let helper = super::factory::helper_name(factory, method);
            let owned = mapped_type(item, None, &syn::parse_quote!(Self));
            let generic = if item.generics.type_params().next().is_some() {
                quote!(<__Carrier>)
            } else {
                quote!()
            };
            factories.push(quote!(pub fn #helper #generic () -> #owned { <#owned as #trait_path>::#method_name() }));
        }
    }
    Ok(quote!(#[doc(hidden)] pub mod #name { use super::*; #owned #(#methods)* #(#factories)* }))
}

pub(super) fn language_type(ty: &Type, names: &[String]) -> syn::Result<Tokens> {
    if !contains_parameter(ty, names) {
        return Ok(quote!(<#ty as ::rils_stdlib::native::bridge::NativeOutput>::output_type()));
    }
    match ty {
        Type::Path(path) if path.qself.is_none() => {
            if let Some(name) = names.iter().find(|name| path.path.is_ident(name)) {
                return Ok(
                    quote!(::rils_stdlib::Type::Variable(#name.into()).substitute(&bindings)),
                );
            }
            let segment = path.path.segments.last().unwrap();
            let name = segment.ident.to_string();
            let args = match &segment.arguments {
                PathArguments::AngleBracketed(args) => args
                    .args
                    .iter()
                    .map(|arg| match arg {
                        GenericArgument::Type(ty) => language_type(ty, names),
                        _ => Err(syn::Error::new_spanned(
                            arg,
                            "bound enum fields require type arguments",
                        )),
                    })
                    .collect::<syn::Result<Vec<_>>>()?,
                _ => Vec::new(),
            };
            Ok(
                quote!({ let arguments = vec![#(#args),*]; ::rils_stdlib::Type::from_builtin_name(#name, &arguments)
                .unwrap_or_else(|| ::rils_stdlib::Type::Named { name: #name.into(), arguments }) }),
            )
        }
        Type::Tuple(tuple) => {
            let fields = tuple
                .elems
                .iter()
                .map(|ty| language_type(ty, names))
                .collect::<syn::Result<Vec<_>>>()?;
            Ok(quote!(::rils_stdlib::Type::Tuple(vec![#(#fields),*])))
        }
        _ => Err(syn::Error::new_spanned(
            ty,
            "unsupported bound enum field type",
        )),
    }
}
