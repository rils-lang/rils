//! Parse exported string methods without losing their Rust trait identity.

use std::collections::BTreeSet;

use quote::{ToTokens, quote};
use syn::{Error, ImplItem, ImplItemFn, Item, ItemImpl, ItemMod, ItemStruct, Path, Type};

use super::super::trait_impls::{self, ConditionalImpl};

pub(super) struct Definition {
    pub item: ItemStruct,
    pub traits: Vec<Path>,
    pub trait_impls: Vec<ConditionalImpl>,
    methods: Vec<ImplItemFn>,
    exported_impls: Vec<ItemImpl>,
}

#[derive(Clone, Copy)]
pub(super) struct Method<'a> {
    pub item: &'a ImplItemFn,
    implementation: Option<&'a ItemImpl>,
}

impl Method<'_> {
    /// Moving parameters requires an owned call frame independently of receiver mode.
    pub fn requires_owned_frame(&self) -> bool {
        self.item.sig.inputs.iter().any(|input| match input {
            syn::FnArg::Receiver(receiver) => receiver.reference.is_none(),
            syn::FnArg::Typed(parameter) => !matches!(parameter.ty.as_ref(), Type::Reference(_)),
        })
    }

    pub fn context_handler(&self) -> syn::Result<Option<Path>> {
        let marker = self
            .item
            .attrs
            .iter()
            .find(|attr| attr.path().is_ident("rils_context"));
        marker.map(|attr| attr.parse_args()).transpose()
    }

    pub fn trait_path(&self) -> Option<&Path> {
        self.implementation
            .and_then(|item| item.trait_.as_ref())
            .map(|(_, path, _)| path)
    }

    pub fn trait_name(&self) -> Option<String> {
        self.trait_path()
            .and_then(|path| path.segments.last())
            .map(|segment| segment.ident.to_string())
    }

    pub fn symbol(&self) -> String {
        let name = &self.item.sig.ident;
        match self.trait_name() {
            Some(trait_name) => format!("core::string::string::{trait_name}::{name}"),
            None => format!("core::string::string::{name}"),
        }
    }

    pub fn invoke(
        &self,
        receiver: Option<proc_macro2::TokenStream>,
        arguments: impl IntoIterator<Item = proc_macro2::TokenStream>,
    ) -> proc_macro2::TokenStream {
        let name = &self.item.sig.ident;
        let arguments = arguments.into_iter().collect::<Vec<_>>();
        let owner = quote!(rils_stdlib::stdlib::string::String);
        match (self.trait_path(), receiver) {
            (Some(path), Some(receiver)) => {
                quote!(<#owner as #path>::#name(#receiver, #(#arguments),*))
            }
            (Some(path), None) => quote!(<#owner as #path>::#name(#(#arguments),*)),
            (None, Some(receiver)) => quote!(#receiver.#name(#(#arguments),*)),
            (None, None) => quote!(#owner::#name(#(#arguments),*)),
        }
    }
}

impl Definition {
    pub fn parse(path: Path, module: ItemMod) -> syn::Result<Self> {
        if !super::is_string(&path) {
            return Err(Error::new_spanned(path, "expected core::string::string"));
        }
        let (_, items) = module
            .content
            .as_ref()
            .ok_or_else(|| Error::new_spanned(&module, "standard-library module must be inline"))?;
        let item = items
            .iter()
            .find_map(|item| match item {
                Item::Struct(item) if item.ident == "String" => Some(item.clone()),
                _ => None,
            })
            .ok_or_else(|| Error::new_spanned(&module, "expected String wrapper"))?;
        let mut traits = trait_impls::parse(&item.attrs)?;
        let mut methods = Vec::new();
        let mut trait_impls = Vec::new();
        let mut exported_impls = Vec::new();
        for implementation in items.iter().filter_map(|item| match item {
            Item::Impl(item)
                if matches!(item.self_ty.as_ref(), Type::Path(path) if path.path.is_ident("String")) =>
            {
                Some(item)
            }
            _ => None,
        }) {
            if implementation.trait_.is_some() {
                if implementation.items.iter().any(|item| {
                    matches!(item, ImplItem::Fn(method) if method.attrs.iter().any(|attr| attr.path().is_ident("export_rils")))
                }) {
                    return Err(Error::new_spanned(
                        implementation,
                        "#[export_rils] requires an inherent implementation",
                    ));
                }
                if let Some(parsed) = trait_impls::parse_impl(
                    implementation,
                    &item.ident,
                    &item.generics,
                    item.attrs.iter().any(|attr| attr.path().is_ident("rils_struct")),
                )? {
                    if implementation.items.iter().any(|item| !matches!(item, ImplItem::Fn(_) | ImplItem::Type(_))) {
                        return Err(Error::new_spanned(
                            implementation,
                            "string trait bridges support methods and associated types",
                        ));
                    }
                    if parsed.requirements.is_empty() {
                        traits.push(trait_impls::implementation_path(implementation)?);
                    } else {
                        trait_impls.push(parsed);
                    }
                    exported_impls.push(implementation.clone());
                }
            } else {
                for member in &implementation.items {
                    if let ImplItem::Fn(method) = member
                        && method.attrs.iter().any(|attr| attr.path().is_ident("export_rils"))
                    {
                        methods.push(method.clone());
                    }
                }
            }
        }
        let definition = Self {
            item,
            traits,
            trait_impls,
            methods,
            exported_impls,
        };
        if definition.methods.is_empty() && definition.exported_impls.is_empty() {
            return Err(Error::new_spanned(
                &module,
                "definition needs an exported method",
            ));
        }
        let mut names = BTreeSet::new();
        for name in definition
            .traits
            .iter()
            .map(|path| path.segments[0].ident.to_string())
            .chain(
                definition
                    .trait_impls
                    .iter()
                    .map(|item| item.trait_name.clone()),
            )
        {
            if !names.insert(name.clone()) {
                return Err(Error::new_spanned(
                    &module,
                    format!("duplicate {name} trait marker"),
                ));
            }
        }
        let mut symbols = BTreeSet::new();
        for method in definition.methods() {
            let item = method.item;
            if method.trait_path().is_none() && !matches!(item.vis, syn::Visibility::Public(_)) {
                return Err(Error::new_spanned(
                    item,
                    "exported string method must be public",
                ));
            }
            if item.block.stmts.is_empty() {
                return Err(Error::new_spanned(item, "native method needs a Rust body"));
            }
            if !item.sig.generics.params.is_empty() || item.sig.generics.where_clause.is_some() {
                return Err(Error::new_spanned(
                    item,
                    "generic string methods have no native conversion",
                ));
            }
            if item.sig.receiver().is_some_and(|receiver| {
                receiver.reference.is_some()
                    && receiver.mutability.is_some()
                    && !item
                        .attrs
                        .iter()
                        .any(|attr| attr.path().is_ident("rils_context"))
            }) {
                return Err(Error::new_spanned(
                    item,
                    "string mutable receiver requires #[rils_context(...)]",
                ));
            }
            if !symbols.insert(method.symbol()) {
                return Err(Error::new_spanned(item, "duplicate exported string method"));
            }
        }
        Ok(definition)
    }

    pub fn methods(&self) -> impl Iterator<Item = Method<'_>> {
        self.methods
            .iter()
            .map(|item| Method {
                item,
                implementation: None,
            })
            .chain(self.exported_impls.iter().flat_map(|implementation| {
                implementation
                    .items
                    .iter()
                    .filter_map(move |member| match member {
                        ImplItem::Fn(item) => Some(Method {
                            item,
                            implementation: Some(implementation),
                        }),
                        _ => None,
                    })
            }))
    }

    pub fn source(&self) -> String {
        let mut source = String::new();
        for line in super::super::documentation(&self.item.attrs).lines() {
            source.push_str(&format!("/// {line}\n"));
        }
        fn write_method(source: &mut String, method: &ImplItemFn) {
            for line in super::super::documentation(&method.attrs).lines() {
                source.push_str(&format!("    /// {line}\n"));
            }
            let signature = method
                .sig
                .to_token_stream()
                .to_string()
                .replace("String", "string");
            source.push_str(&format!("    {signature} {{}}\n"));
        }
        if !self.methods.is_empty() {
            source.push_str("impl string {\n");
            for method in &self.methods {
                write_method(&mut source, method);
            }
            source.push_str("}\n");
        }
        for implementation in &self.exported_impls {
            let (_, path, _) = implementation.trait_.as_ref().expect("marked trait impl");
            let name = &path.segments.last().expect("trait path").ident;
            source.push_str(&format!("impl {name} for string {{\n"));
            for member in &implementation.items {
                if let ImplItem::Fn(method) = member {
                    write_method(&mut source, method);
                } else if let ImplItem::Type(item) = member {
                    source.push_str(&format!("    {}\n", item.to_token_stream()));
                }
            }
            source.push_str("}\n");
        }
        source
    }
}
