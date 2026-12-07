//! Rust-backed declarations for Rils built-in traits.

use crate::native_entries::Table;
use proc_macro::TokenStream;
use quote::{ToTokens, quote};
use syn::{
    Error, FnArg, ItemTrait, Path, ReturnType, Token, TraitItem, TraitItemFn, Type,
    parse::{Parse, ParseStream},
    parse_macro_input,
};

use crate::type_patterns;

struct Header {
    module: Path,
}

impl Parse for Header {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let module = input.parse()?;
        if !input.is_empty() {
            return Err(input.error("unexpected trait binding arguments"));
        }
        Ok(Self { module })
    }
}

struct Input {
    header: Header,
    item: ItemTrait,
}

impl Parse for Input {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let module = input.parse()?;
        input.parse::<Token![;]>()?;
        let item = input.parse()?;
        Ok(Self {
            header: Header { module },
            item,
        })
    }
}

impl Input {
    fn validate(&self) -> syn::Result<()> {
        let name = self.item.ident.to_string();
        let module = self
            .header
            .module
            .to_token_stream()
            .to_string()
            .replace(' ', "");
        let rust = self.rust_binding()?;
        let rust = rust.to_token_stream().to_string().replace(' ', "");
        let valid = match name.as_str() {
            "Clone" => module == "core::clone::clone" && rust == "::core::clone::Clone",
            "Copy" => module == "core::clone::copy" && rust == "::core::marker::Copy",
            "Default" => module == "core::default::default" && rust == "::core::default::Default",
            "Eq" => module == "core::cmp::eq" && rust == "::core::cmp::Eq",
            "Hash" => module == "core::hash::hash" && rust == "::core::hash::Hash",
            "BitFlags" => module == "core::bit_flags::bit_flags" && rust == "super::BitFlagsMarker",
            _ => self
                .item
                .attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("rils_trait")),
        };
        if !valid {
            return Err(Error::new_spanned(
                &self.item,
                "unsupported built-in trait binding",
            ));
        }
        if !matches!(self.item.vis, syn::Visibility::Public(_)) {
            return Err(Error::new_spanned(
                &self.item,
                "built-in trait must be public",
            ));
        }
        if self
            .item
            .generics
            .params
            .iter()
            .any(|parameter| !matches!(parameter, syn::GenericParam::Type(_)))
        {
            return Err(Error::new_spanned(
                &self.item.generics,
                "Rils trait parameters must be types",
            ));
        }
        let methods = self.methods()?;
        self.associated_types()?;
        if (matches!(name.as_str(), "Clone" | "Default" | "Hash") && methods.len() != 1)
            || (matches!(name.as_str(), "Copy" | "Eq" | "BitFlags") && !methods.is_empty())
        {
            return Err(Error::new_spanned(
                &self.item,
                "unexpected built-in trait methods",
            ));
        }
        if let Some(method) = methods.first() {
            let valid_signature = match name.as_str() {
                "Clone" => {
                    method.sig.ident == "clone"
                        && method.sig.inputs.len() == 1
                        && matches!(method.sig.inputs.first(), Some(FnArg::Receiver(receiver)) if receiver.reference.is_some() && receiver.mutability.is_none())
                }
                "Default" => method.sig.ident == "default" && method.sig.inputs.is_empty(),
                "Hash" => valid_hash_signature(method),
                _ => true,
            };
            if !valid_signature
                || (matches!(name.as_str(), "Clone" | "Default")
                    && (!method.sig.generics.params.is_empty()
                        || method.sig.generics.where_clause.is_some()))
                || (matches!(name.as_str(), "Clone" | "Default")
                    && !matches!(&method.sig.output, ReturnType::Type(_, ty) if matches!(ty.as_ref(), Type::Path(path) if path.path.is_ident("Self"))))
            {
                return Err(Error::new_spanned(
                    method,
                    "expected the bound Rust trait's required method signature",
                ));
            }
        }
        Ok(())
    }

    fn rust_binding(&self) -> syn::Result<&Path> {
        let mut matching = self.item.supertraits.iter().filter_map(|bound| {
            let syn::TypeParamBound::Trait(bound) = bound else {
                return None;
            };
            let path = &bound.path;
            (path.segments.len() > 1
                && path.segments.last().is_some_and(|part| {
                    part.ident == self.item.ident
                        || (self.item.ident == "BitFlags" && part.ident == "BitFlagsMarker")
                }))
            .then_some(path)
        });
        let binding = matching.next().ok_or_else(|| {
            Error::new_spanned(
                &self.item.supertraits,
                "expected a qualified Rust trait path in the supertraits",
            )
        })?;
        if matching.next().is_some() {
            return Err(Error::new_spanned(
                &self.item.supertraits,
                "ambiguous Rust trait binding",
            ));
        }
        Ok(binding)
    }

    fn methods(&self) -> syn::Result<Vec<&TraitItemFn>> {
        self.item
            .items
            .iter()
            .filter_map(|item| match item {
                TraitItem::Fn(method) => Some(Ok(method)),
                TraitItem::Type(_) => None,
                _ => Some(Err(Error::new_spanned(item, "unsupported trait item"))),
            })
            .collect()
    }

    fn associated_types(&self) -> syn::Result<Vec<&syn::TraitItemType>> {
        self.item
            .items
            .iter()
            .filter_map(|item| {
                let TraitItem::Type(associated) = item else {
                    return None;
                };
                Some(
                    if associated.generics.params.is_empty() && associated.default.is_none() {
                        Ok(associated)
                    } else {
                        Err(Error::new_spanned(
                            associated,
                            "associated type cannot have generics or a default",
                        ))
                    },
                )
            })
            .collect()
    }

    fn source(&self) -> String {
        let mut source = String::new();
        for line in super::documentation(&self.item.attrs).lines() {
            source.push_str(&format!("/// {line}\n"));
        }
        let methods = self.methods().expect("validated trait");
        let associated = self.associated_types().expect("validated trait");
        let rust = self.rust_binding().expect("validated binding");
        let generics = self
            .item
            .generics
            .to_token_stream()
            .to_string()
            .replace(' ', "");
        let bounds = self
            .item
            .supertraits
            .iter()
            .filter_map(|bound| {
                let syn::TypeParamBound::Trait(bound) = bound else {
                    return None;
                };
                (bound.path.to_token_stream().to_string() != rust.to_token_stream().to_string())
                    .then(|| {
                        bound
                            .path
                            .segments
                            .last()
                            .unwrap()
                            .to_token_stream()
                            .to_string()
                            .replace(' ', "")
                    })
            })
            .collect::<Vec<_>>();
        if methods.is_empty() && associated.is_empty() {
            if bounds.is_empty() {
                source.push_str(&format!("pub trait {}{} {{}}\n", self.item.ident, generics));
            } else {
                source.push_str(&format!(
                    "pub trait {}{}: {} {{}}\n",
                    self.item.ident,
                    generics,
                    bounds.join(" + ")
                ));
            }
            return source;
        }
        if bounds.is_empty() {
            source.push_str(&format!("pub trait {}{} {{\n", self.item.ident, generics));
        } else {
            source.push_str(&format!(
                "pub trait {}{}: {} {{\n",
                self.item.ident,
                generics,
                bounds.join(" + ")
            ));
        }
        for associated in associated {
            for line in super::documentation(&associated.attrs).lines() {
                source.push_str(&format!("    /// {line}\n"));
            }
            source.push_str(&format!("    type {};\n", associated.ident));
        }
        for method in methods {
            for line in super::documentation(&method.attrs).lines() {
                source.push_str(&format!("    /// {line}\n"));
            }
            let mut signature = method.sig.clone();
            signature.inputs.pop_punct();
            let signature = signature
                .to_token_stream()
                .to_string()
                .replace(" (", "(")
                .replace("& self", "&self");
            if let Some(body) = &method.default {
                source.push_str(&format!("    {signature} {}\n", body.to_token_stream()));
            } else {
                source.push_str(&format!("    {signature};\n"));
            }
        }
        source.push_str("}\n");
        source
    }

    fn metadata(&self) -> syn::Result<proc_macro2::TokenStream> {
        let name = self.item.ident.to_string();
        let source = self.source();
        let type_parameters = self
            .item
            .generics
            .type_params()
            .map(|parameter| parameter.ident.to_string())
            .collect::<Vec<_>>();
        let docs = super::documentation(&self.item.attrs);
        let rust = self.rust_binding()?;
        let supertraits = self
            .item
            .supertraits
            .iter()
            .filter_map(|bound| {
                let syn::TypeParamBound::Trait(bound) = bound else {
                    return None;
                };
                (bound.path.to_token_stream().to_string() != rust.to_token_stream().to_string())
                    .then(|| {
                        bound
                            .path
                            .segments
                            .last()
                            .unwrap()
                            .to_token_stream()
                            .to_string()
                            .replace(' ', "")
                    })
            })
            .collect::<Vec<_>>();
        let associated = self
            .associated_types()?
            .into_iter()
            .map(|item| {
                let name = item.ident.to_string();
                let docs = super::documentation(&item.attrs);
                quote!(crate::BuiltinMember {
                    name: #name,
                    trait_name: None,
                    kind: crate::BuiltinMemberKind::AssociatedType,
                    signature: None,
                    value_type: Some(TypePattern::Unknown),
                    receiver: None,
                    native_symbol: None,
                    native_bridge: false,
                    required: false,
                    borrows_from_receiver_only: false,
                    type_parameters: &[],
                    documentation: #docs,
                })
            })
            .collect::<Vec<_>>();
        let trait_name = self.item.ident.to_string();
        let methods = self.methods()?.into_iter().map(|method| {
            let name = method.sig.ident.to_string();
            let docs = super::documentation(&method.attrs);
            let has_receiver = matches!(method.sig.inputs.first(), Some(FnArg::Receiver(_)));
            let names = super::parameter_names(&method.sig);
            // Method parameters can appear in argument and result types just as
            // trait parameters do. Preserve their bounds in the shared metadata.
            let mut generics = self.item.generics.clone();
            generics.params.extend(method.sig.generics.params.iter().cloned());
            let parameters = method.sig.inputs.iter().skip(usize::from(has_receiver)).map(|argument| {
                let FnArg::Typed(argument) = argument else {
                    return Err(Error::new_spanned(argument, "unexpected receiver"));
                };
                type_patterns::with_generics(&argument.ty, &generics)
            }).collect::<syn::Result<Vec<_>>>()?;
            let result = match &method.sig.output {
                ReturnType::Default => quote!(crate::TypePattern::Unit),
                ReturnType::Type(_, ty) => type_patterns::with_generics(ty, &generics)?,
            };
            let kind = if has_receiver { quote!(crate::BuiltinMemberKind::Method) } else { quote!(crate::BuiltinMemberKind::AssociatedFunction) };
            let receiver = match method.sig.receiver() {
                Some(receiver) if receiver.reference.is_none() => quote!(Some(crate::ReceiverMode::Owned)),
                Some(receiver) if receiver.mutability.is_some() => quote!(Some(crate::ReceiverMode::Mutable)),
                Some(_) => quote!(Some(crate::ReceiverMode::Shared)),
                None => quote!(None),
            };
            let native_default = method
                .attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("rils_native_default"));
            let required = method.default.is_none() && !native_default;
            let native_bridge = native_default
                || method
                    .attrs
                    .iter()
                    .any(|attribute| attribute.path().is_ident("rils_context"));
            let native_symbol = if (required || native_bridge) && has_receiver {
                let symbol = format!("{trait_name}::{name}");
                quote!(Some(#symbol))
            } else {
                quote!(None)
            };
            let type_parameters = method.sig.generics.type_params().map(|parameter| parameter.ident.to_string()).collect::<Vec<_>>();
            Ok(quote! {
                crate::BuiltinMember {
                    name: #name,
                    trait_name: None,
                    kind: #kind,
                    signature: Some(crate::BuiltinSignature { parameter_names: &[#(#names),*], parameter_capabilities: &[], parameters: &[#(#parameters),*], result: #result, variadic: false }),
                    value_type: None,
                    receiver: #receiver,
                    native_symbol: #native_symbol,
                    native_bridge: #native_bridge,
                    required: #required,
                    borrows_from_receiver_only: false,
                    type_parameters: &[#(#type_parameters),*],
                    documentation: #docs,
                }
            })
        }).collect::<syn::Result<Vec<_>>>()?;
        let backend = if self.methods()?.iter().any(|method| {
            method.default.is_none()
                && matches!(method.sig.inputs.first(), Some(FnArg::Receiver(_)))
        }) {
            quote!(crate::BuiltinBackend::Runtime)
        } else {
            quote!(crate::BuiltinBackend::Metadata)
        };
        let pattern_import = if methods.is_empty() {
            quote!()
        } else {
            quote!(
                use crate::TypePattern;
            )
        };
        Ok(quote! {
            #pattern_import
            pub const DECLARATION: crate::BuiltinDeclaration = crate::BuiltinDeclaration {
            structural_sequence: None,
                path: #name,
                kind: crate::BuiltinKind::Trait,
                opaque_native: false,
                fundamental: false,
                    layout: None,
            native_instances: &[],
            entry: None,
            syntax_constructors: &[],
                source: Some(#source),
                supertraits: &[#(#supertraits),*],
                trait_impls: &[],
                type_parameters: &[#(#type_parameters),*],
                members: &[#(#associated,)* #(#methods),*],
                signature: None,
                native_symbol: None,
                backend: #backend,
                documentation: #docs,
            };
        })
    }
}

fn valid_hash_signature(method: &TraitItemFn) -> bool {
    let mut generics = method.sig.generics.type_params();
    let Some(parameter) = generics.next() else {
        return false;
    };
    let hasher_bound = matches!(parameter.bounds.iter().collect::<Vec<_>>().as_slice(),
        [syn::TypeParamBound::Trait(bound)] if bound.path.segments.last().is_some_and(|part| part.ident == "Hasher"));
    let state = method.sig.inputs.iter().nth(1);
    method.sig.ident == "hash"
        && method.sig.inputs.len() == 2
        && method.sig.generics.params.len() == 1
        && method.sig.generics.where_clause.is_none()
        && hasher_bound
        && matches!(method.sig.inputs.first(), Some(FnArg::Receiver(receiver)) if receiver.reference.is_some() && receiver.mutability.is_none())
        && matches!(state, Some(FnArg::Typed(argument)) if matches!(argument.ty.as_ref(), Type::Reference(reference)
            if reference.mutability.is_some() && matches!(reference.elem.as_ref(), Type::Path(path) if path.path.is_ident(&parameter.ident))))
        && matches!(method.sig.output, ReturnType::Default)
}

pub(super) fn mixed_trait_binding(module: Path, item: ItemTrait) -> syn::Result<Path> {
    let input = Input {
        header: Header { module },
        item,
    };
    input.validate()?;
    Ok(input.rust_binding()?.clone())
}

/// Collect trait-owned context implementations without a separate runtime catalogue.
pub(crate) fn registry_tokens(
    module: Path,
    item: ItemTrait,
) -> syn::Result<Option<proc_macro2::TokenStream>> {
    if !item.items.iter().any(|item| {
        matches!(item, TraitItem::Fn(method) if method.attrs.iter().any(|attribute| attribute.path().is_ident("rils_context")))
    }) {
        return Ok(None);
    }
    let input = Input {
        header: Header { module },
        item,
    };
    input.validate()?;
    let trait_name = &input.item.ident;
    let mut arms = Vec::new();

    for method in input.methods()? {
        let markers = method
            .attrs
            .iter()
            .filter(|attribute| attribute.path().is_ident("rils_context"))
            .collect::<Vec<_>>();
        let handler: Path = match markers.as_slice() {
            [] => continue,
            [marker] => marker.parse_args()?,
            _ => {
                return Err(Error::new_spanned(
                    method,
                    "only one context handler is allowed",
                ));
            }
        };
        if method.sig.receiver().is_none() {
            return Err(Error::new_spanned(
                method,
                "trait context handlers require a receiver method",
            ));
        }
        let symbol = format!("{trait_name}::{}", method.sig.ident);
        let arity = method.sig.inputs.len();
        arms.push((symbol.clone(), quote!(if arguments.len() == #arity {
                #handler(context, arguments)
            } else {
                Err(format!("native method `{}` expects {} arguments, found {}", #symbol, #arity, arguments.len()).into())
            })));
    }
    if arms.is_empty() {
        return Ok(None);
    }
    Ok(Some(Table::Context.emit(arms)))
}

pub(crate) fn expand_source(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as Input);
    match input.validate() {
        Ok(()) => {
            let source = input.source();
            quote!(#source).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}

pub(crate) fn expand_metadata(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as Input);
    match input.validate().and_then(|()| input.metadata()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_trait_default_body() {
        let input: Input = syn::parse_quote! {
            core::iter::iterator;
            #[rils_trait]
            pub trait Iterator: ::std::iter::Iterator {
                type Item;
                fn next(&mut self) -> Option<<Self as Iterator>::Item>;
                fn count(mut self) -> usize {
                    let mut count = 0usize;
                    while self.next().is_some() {
                        count = count + 1usize;
                    }
                    count
                }
            }
        };
        input.validate().unwrap();
        let source = input.source();
        assert!(source.contains("fn count(mut self) -> usize {"));
        let program =
            rils_syntax::parser::parse_builtin_declarations(rils_syntax::lex(&source).unwrap())
                .unwrap();
        let rils_syntax::ast::Stmt::Trait { methods, .. } = &program.statements[0] else {
            panic!("expected trait");
        };
        assert!(
            methods
                .iter()
                .find(|method| method.name == "count")
                .unwrap()
                .body
                .is_some()
        );
    }

    #[test]
    fn clone_binding_generates_the_existing_rils_contract() {
        let input = Input {
            header: syn::parse_quote!(core::clone::clone),
            item: syn::parse_quote! {
                /// Explicit owned duplication.
                pub trait Clone: ::core::clone::Clone {
                    /// Explicitly duplicates an owned value.
                    fn clone(&self) -> Self;
                }
            },
        };
        input.validate().unwrap();
        assert_eq!(
            input.source(),
            "/// Explicit owned duplication.\npub trait Clone {\n    /// Explicitly duplicates an owned value.\n    fn clone(&self) -> Self;\n}\n"
        );
        assert!(
            input
                .metadata()
                .unwrap()
                .to_string()
                .contains("BuiltinKind :: Trait")
        );
        let metadata = input.metadata().unwrap().to_string();
        assert!(metadata.contains("native_symbol : Some"));
    }

    #[test]
    fn rejects_a_trait_binding_with_a_different_rust_contract() {
        let input = Input {
            header: syn::parse_quote!(core::clone::copy),
            item: syn::parse_quote!(
                pub trait Copy: ::core::clone::Clone {}
            ),
        };
        assert!(input.validate().is_err());
    }

    #[test]
    fn default_binding_generates_associated_constructor() {
        let input = Input {
            header: syn::parse_quote!(core::default::default),
            item: syn::parse_quote! {
                pub trait Default: ::core::default::Default {
                    fn default() -> Self;
                }
            },
        };
        input.validate().unwrap();
        assert!(input.source().contains("fn default() -> Self;"));
        let metadata = input.metadata().unwrap().to_string();
        assert!(metadata.contains("BuiltinMemberKind :: AssociatedFunction"));
        assert!(metadata.contains("BuiltinBackend :: Metadata"));
    }

    #[test]
    fn marker_traits_keep_rils_supertraits() {
        for (module, item, expected) in [
            (
                syn::parse_quote!(core::clone::copy),
                syn::parse_quote!(
                    pub trait Copy: Clone + ::core::marker::Copy {}
                ),
                "pub trait Copy: Clone {}",
            ),
            (
                syn::parse_quote!(core::cmp::eq),
                syn::parse_quote!(
                    pub trait Eq: ::core::cmp::Eq {}
                ),
                "pub trait Eq {}",
            ),
            (
                syn::parse_quote!(core::bit_flags::bit_flags),
                syn::parse_quote!(
                    pub trait BitFlags: super::BitFlagsMarker {}
                ),
                "pub trait BitFlags {}",
            ),
        ] {
            let input = Input {
                header: Header { module },
                item,
            };
            input.validate().unwrap();
            assert_eq!(input.source(), format!("{expected}\n"));
        }
    }
}
