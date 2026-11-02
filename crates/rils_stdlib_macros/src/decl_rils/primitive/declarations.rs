//! Rils source and declaration metadata for each concrete numeric instance.

use super::Definition;
use crate::type_patterns;
use proc_macro::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{Error, FnArg, ItemMod, Path, ReturnType, Type};

impl Definition {
    pub(super) fn rils_source(&self) -> String {
        let mut source = String::new();
        let mut mappings = self.family.iter().collect::<Vec<_>>();
        const INTEGER_ORDER: &[&str] = &[
            "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        ];
        let order = if self.float {
            &["f32", "f64"][..]
        } else {
            INTEGER_ORDER
        };
        mappings.sort_by_key(|mapping| {
            order
                .iter()
                .position(|name| mapping.primitive == *name)
                .expect("validated numeric primitive")
        });
        for mapping in mappings {
            source.push_str(&format!("impl {} {{\n", mapping.primitive));
            for method in &self.methods {
                let docs = super::super::documentation(&method.attrs);
                for line in docs.lines() {
                    source.push_str(&format!("    /// {line}\n"));
                }
                if method
                    .attrs
                    .iter()
                    .any(|attr| attr.path().is_ident("constant"))
                {
                    source.push_str("    #[constant]\n");
                }
                let mut signature = method.sig.clone();
                signature.generics.where_clause = None;
                let signature = signature
                    .to_token_stream()
                    .to_string()
                    .replace("String", "string")
                    .replace("Integer", "integer");
                source.push_str(&format!("    {signature} {{}}\n"));
            }
            source.push_str("}\n");
            for implementation in &self.exported_impls {
                let trait_name = &implementation
                    .trait_
                    .as_ref()
                    .expect("trait impl")
                    .1
                    .segments
                    .last()
                    .expect("trait name")
                    .ident;
                source.push_str(&format!("impl {trait_name} for {} {{\n", mapping.primitive));
                for member in &implementation.items {
                    if let syn::ImplItem::Type(item) = member {
                        source.push_str(&format!("    {}\n", item.to_token_stream()));
                        continue;
                    }
                    let syn::ImplItem::Fn(method) = member else {
                        unreachable!()
                    };
                    for line in super::super::documentation(&method.attrs).lines() {
                        source.push_str(&format!("    /// {line}\n"));
                    }
                    let signature = method.sig.to_token_stream().to_string();
                    source.push_str(&format!("    {signature} {{}}\n"));
                }
                source.push_str("}\n");
            }
        }
        source
    }
}

pub(super) fn expand_metadata(path: Path, module: ItemMod) -> TokenStream {
    let definition = match Definition::parse(path, module) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    let methods = definition
        .methods
        .iter()
        .filter(|method| !method.attrs.iter().any(|attr| attr.path().is_ident("constant")))
        .map(|method| {
            let name = method.sig.ident.to_string();
            let id_path = format!("{}::{name}", if definition.float { "core::float" } else { "core::integer" });
            let documentation = super::super::documentation(&method.attrs);
            let receiver = method.sig.receiver();
            let kind = if receiver.is_some() {
                quote!(crate::IntrinsicKind::Method)
            } else {
                quote!(crate::IntrinsicKind::AssociatedFunction)
            };
            let parameters = method
                .sig
                .inputs
                .iter()
                .skip(usize::from(receiver.is_some()))
                .map(|input| {
                    let FnArg::Typed(parameter) = input else {
                        return Err(Error::new_spanned(input, "unexpected receiver"));
                    };
                    if matches!(parameter.ty.as_ref(), Type::Path(path) if path.path.is_ident("Integer")) {
                        Ok(quote!(TypePattern::AnyInteger))
                    } else {
                        type_patterns::tokens(&parameter.ty)
                    }
                })
                .collect::<syn::Result<Vec<_>>>()?;
            let result = match &method.sig.output {
                ReturnType::Default => quote!(crate::TypePattern::Unit),
                ReturnType::Type(_, ty) => type_patterns::tokens(ty)?,
            };
            Ok(quote! {
                crate::IntrinsicDeclaration {
                    symbol: #id_path,
                    name: #name,
                    kind: #kind,
                    signature: crate::BuiltinSignature {
                        parameters: &[#(#parameters),*], result: #result, variadic: false,
                    },
                    documentation: #documentation,
                }
            })
        })
        .collect::<syn::Result<Vec<_>>>();
    let constants = definition
        .methods
        .iter()
        .filter(|method| {
            method
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("constant"))
        })
        .map(|method| {
            let name = method.sig.ident.to_string();
            let variant_name = match name.as_str() {
                "MIN" => "Min",
                "MAX" => "Max",
                "BITS" if !definition.float => "Bits",
                "EPSILON" if definition.float => "Epsilon",
                "MIN_POSITIVE" if definition.float => "MinPositive",
                "NAN" if definition.float => "Nan",
                "INFINITY" if definition.float => "Infinity",
                "NEG_INFINITY" if definition.float => "NegInfinity",
                _ => return Err(Error::new_spanned(method, "unsupported numeric constant")),
            };
            let variant = format_ident!("{variant_name}");
            let documentation = super::super::documentation(&method.attrs);
            let ReturnType::Type(_, ty) = &method.sig.output else {
                return Err(Error::new_spanned(
                    method,
                    "constant requires a return type",
                ));
            };
            let value_type = type_patterns::tokens(ty)?;
            let value_field = if definition.float {
                quote!()
            } else {
                quote!(value_type: #value_type,)
            };
            let (declaration, id) = if definition.float {
                (
                    quote!(crate::FloatConstantDeclaration),
                    quote!(crate::FloatConstantId),
                )
            } else {
                (
                    quote!(crate::IntegerConstantDeclaration),
                    quote!(crate::IntegerConstantId),
                )
            };
            Ok(quote! {
                #declaration {
                    id: #id::#variant,
                    name: #name,
                    #value_field
                    documentation: #documentation,
                }
            })
        })
        .collect::<syn::Result<Vec<_>>>();
    let constant_type = if definition.float {
        quote!(crate::FloatConstantDeclaration)
    } else {
        quote!(crate::IntegerConstantDeclaration)
    };
    let declarations = definition
        .family
        .iter()
        .map(|mapping| {
            let name = mapping.primitive.to_string();
            let implementations = super::super::trait_impls::tokens(&name, &definition.traits, &[]);
            let documentation = format!("The `{name}` numeric primitive.");
            let members = super::trait_calls::members(&definition, mapping)?;
            Ok(quote! {
                crate::BuiltinDeclaration {
                    path: #name,
                    kind: crate::BuiltinKind::Primitive,
                    opaque_native: false,
                    source: None,
                    supertraits: &[],
                    trait_impls: #implementations,
                    type_parameters: &[],
                    members: &[#(#members),*],
                    signature: None,
                    native_symbol: None,
                    backend: crate::BuiltinBackend::Intrinsic,
                    documentation: #documentation,
                }
            })
        })
        .collect::<syn::Result<Vec<_>>>();
    match (methods, constants, declarations) {
        (Ok(methods), Ok(constants), Ok(declarations)) => quote! {
            use crate::TypePattern;
            pub const INTRINSICS: &[crate::IntrinsicDeclaration] = &[#(#methods),*];
            pub const CONSTANTS: &[#constant_type] = &[#(#constants),*];
            pub const DECLARATIONS: &[crate::BuiltinDeclaration] = &[#(#declarations),*];
        }
        .into(),
        (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
            error.into_compile_error().into()
        }
    }
}

pub(super) fn expand_source(path: Path, module: ItemMod) -> TokenStream {
    match Definition::parse(path, module) {
        Ok(definition) => {
            let source = definition.rils_source();
            quote!(#source).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}

pub(super) fn expand_trait_impls(path: Path, module: ItemMod) -> TokenStream {
    match Definition::parse(path, module) {
        Ok(definition) => {
            let entries = definition.family.iter().flat_map(|mapping| {
                super::super::trait_impls::entries(
                    &mapping.primitive.to_string(),
                    &definition.traits,
                    &[],
                )
            });
            quote!(pub const TRAIT_IMPLS: &[crate::BuiltinTraitImpl] = &[#(#entries),*];).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}
