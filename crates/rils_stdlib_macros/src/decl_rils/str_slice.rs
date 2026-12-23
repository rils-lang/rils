//! Native declaration support for the built-in unsized `str` primitive.

use proc_macro::TokenStream;
use quote::{ToTokens, quote};
use syn::{Error, FnArg, ImplItem, ImplItemFn, Item, ItemMod, ItemStruct, Path, ReturnType, Type};

use crate::native_entries::Table;
use crate::type_patterns;

use super::trait_impls;

pub(crate) fn is_str(path: &Path) -> bool {
    path.to_token_stream()
        .to_string()
        .replace("r#", "")
        .replace(' ', "")
        == "core::str::str"
}

struct Definition {
    item: ItemStruct,
    traits: Vec<Path>,
    methods: Vec<ImplItemFn>,
}

impl Definition {
    fn parse(path: Path, module: ItemMod) -> syn::Result<Self> {
        if !is_str(&path) {
            return Err(Error::new_spanned(path, "expected core::str::str"));
        }
        let (_, items) = module
            .content
            .as_ref()
            .ok_or_else(|| Error::new_spanned(&module, "standard-library module must be inline"))?;
        let item = items
            .iter()
            .find_map(|item| match item {
                Item::Struct(item) if item.ident == "Str" => Some(item.clone()),
                _ => None,
            })
            .ok_or_else(|| Error::new_spanned(&module, "expected Str wrapper"))?;
        let traits = trait_impls::parse(&item.attrs)?;
        let mut methods = Vec::new();
        for implementation in items.iter().filter_map(|item| match item {
            Item::Impl(item)
                if item.trait_.is_none()
                    && matches!(item.self_ty.as_ref(), Type::Path(path) if path.path.is_ident("Str")) =>
            {
                Some(item)
            }
            _ => None,
        }) {
            for member in &implementation.items {
                if let ImplItem::Fn(method) = member
                    && method
                        .attrs
                        .iter()
                        .any(|attr| attr.path().is_ident("export_rils"))
                {
                    methods.push(method.clone());
                }
            }
        }
        if methods.is_empty() {
            return Err(Error::new_spanned(
                &module,
                "str definition needs an exported method",
            ));
        }
        Ok(Self {
            item,
            traits,
            methods,
        })
    }

    fn source(&self) -> String {
        let mut source = String::new();
        for line in super::documentation(&self.item.attrs).lines() {
            source.push_str(&format!("/// {line}\n"));
        }
        source.push_str("impl str {\n");
        for method in &self.methods {
            for line in super::documentation(&method.attrs).lines() {
                source.push_str(&format!("    /// {line}\n"));
            }
            let signature = method
                .sig
                .to_token_stream()
                .to_string()
                .replace("String", "string");
            source.push_str(&format!("    {signature} {{}}\n"));
        }
        source.push_str("}\n");
        source
    }
}

fn context_handler(method: &ImplItemFn) -> syn::Result<Path> {
    let marker = method
        .attrs
        .iter()
        .find(|attr| attr.path().is_ident("rils_context"))
        .ok_or_else(|| {
            Error::new_spanned(method, "exported str method requires #[rils_context(...)]")
        })?;
    marker.parse_args()
}

pub(super) fn expand_source(path: Path, module: ItemMod) -> TokenStream {
    match Definition::parse(path, module) {
        Ok(definition) => {
            let source = definition.source();
            quote!(#source).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}

pub(super) fn expand_trait_impls(path: Path, module: ItemMod) -> TokenStream {
    match Definition::parse(path, module) {
        Ok(definition) => {
            let implementations = trait_impls::tokens("str", &definition.traits, &[]);
            quote!(pub const TRAIT_IMPLS: &[crate::BuiltinTraitImpl] = #implementations;).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}

pub(super) fn expand_metadata(path: Path, module: ItemMod) -> TokenStream {
    let definition = match Definition::parse(path, module) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    let documentation = super::documentation(&definition.item.attrs);
    let implementations = trait_impls::tokens("str", &definition.traits, &[]);
    let methods = definition
        .methods
        .iter()
        .map(|method| {
            let name = method.sig.ident.to_string();
            let id_path = format!("core::str::str::{name}");
            let borrows_from_receiver_only = method
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("rils_receiver_only_borrow"));
            let docs = super::documentation(&method.attrs);
            let names = super::parameter_names(&method.sig);
            let (kind, receiver, start) = if method.sig.receiver().is_some() {
                (
                    quote!(crate::BuiltinMemberKind::Method),
                    quote!(Some(crate::ReceiverMode::Shared)),
                    1,
                )
            } else {
                (
                    quote!(crate::BuiltinMemberKind::AssociatedFunction),
                    quote!(None),
                    0,
                )
            };
            let parameters = method
                .sig
                .inputs
                .iter()
                .skip(start)
                .map(|input| {
                    let FnArg::Typed(parameter) = input else {
                        return Err(Error::new_spanned(input, "unexpected receiver"));
                    };
                    type_patterns::tokens(&parameter.ty)
                })
                .collect::<syn::Result<Vec<_>>>()?;
            let result = if let Some(attr) = method
                .attrs
                .iter()
                .find(|attr| attr.path().is_ident("rils_return"))
            {
                let ty: Type = attr.parse_args()?;
                type_patterns::tokens(&ty)?
            } else {
                match &method.sig.output {
                    ReturnType::Default => quote!(TypePattern::Unit),
                    ReturnType::Type(_, ty) => type_patterns::tokens(ty)?,
                }
            };
            Ok(quote! {
                crate::BuiltinMember {
                    name: #name,
                    trait_name: None,
                    kind: #kind,
                    signature: Some(crate::BuiltinSignature {
                        parameter_names: &[#(#names),*],
                        parameter_capabilities: &[],
                        parameters: &[#(#parameters),*],
                        result: #result,
                        variadic: false,
                    }),
                    value_type: None,
                    receiver: #receiver,
                    native_symbol: Some(#id_path),
                    native_bridge: true,
                    required: true,
                    borrows_from_receiver_only: #borrows_from_receiver_only,
                    type_parameters: &[],
                    documentation: #docs,
                }
            })
        })
        .collect::<syn::Result<Vec<_>>>();
    match methods {
        Ok(methods) => quote! {
            use crate::TypePattern;
            pub const DECLARATION: crate::BuiltinDeclaration = crate::BuiltinDeclaration {
                structural_sequence: None,
                path: "str",
                kind: crate::BuiltinKind::Primitive,
                opaque_native: false,
                fundamental: false,
                layout: None,
                native_instances: &[],
                entry: None,
                syntax_constructors: &[],
                source: None,
                supertraits: &[],
                trait_impls: #implementations,
                type_parameters: &[],
                members: &[#(#methods),*],
                signature: None,
                native_symbol: None,
                backend: crate::BuiltinBackend::Runtime,
                documentation: #documentation,
            };
        }
        .into(),
        Err(error) => error.into_compile_error().into(),
    }
}

pub(super) fn expand_native(path: Path, module: ItemMod) -> TokenStream {
    native_tokens(path, module)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

pub(super) fn native_tokens(path: Path, module: ItemMod) -> syn::Result<proc_macro2::TokenStream> {
    let definition = Definition::parse(path, module)?;
    let mut arms = Vec::new();
    for method in &definition.methods {
        let handler = context_handler(method)?;
        let name = &method.sig.ident;
        let symbol = format!("core::str::str::{name}");
        let arity = method.sig.inputs.len();
        arms.push((
            symbol.clone(),
            quote! {
                if arguments.len() == #arity {
                    #handler(context, arguments)
                } else {
                    Err(format!("native method `{}` expects {} arguments, found {}", #symbol, #arity, arguments.len()).into())
                }
            },
        ));
    }
    Ok(Table::Context.emit(arms))
}
