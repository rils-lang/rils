use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::{
    Error, ItemMod, Path, Token, Type,
    parse::{Parse, ParseStream},
    parse_macro_input,
};

mod enum_definition;
use enum_definition::{Definition, metadata_tokens, rils_source};

pub(crate) mod export_module;
pub(crate) mod function_definition;
pub(crate) mod metadata_registry;
mod native_bridge;
mod primitive;
mod source_impl;
mod str_slice;
mod string;
mod sum;
use sum::native_tokens;
pub(crate) mod structure;
pub(crate) mod trait_definition;
pub(crate) mod trait_impls;

fn parameter_names(signature: &syn::Signature) -> Vec<String> {
    signature
        .inputs
        .iter()
        .filter_map(|argument| match argument {
            syn::FnArg::Receiver(_) => None,
            syn::FnArg::Typed(argument) => Some(match argument.pat.as_ref() {
                syn::Pat::Ident(name) => name.ident.to_string(),
                _ => "_".to_owned(),
            }),
        })
        .collect()
}

struct DefinitionInput {
    path: Path,
    item: ItemMod,
}

impl Parse for DefinitionInput {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let path = input.parse()?;
        input.parse::<Token![;]>()?;
        let item = input.parse()?;
        if !input.is_empty() {
            return Err(input.error("unexpected tokens after module"));
        }
        Ok(Self { path, item })
    }
}

pub(crate) fn expand_definition(attribute: TokenStream, item: TokenStream) -> TokenStream {
    let path = match syn::parse::<Path>(attribute) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    let original = match syn::parse::<ItemMod>(item) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    if primitive::contains_mapping(&original) {
        if export_module::has_export_markers(&original) {
            return Error::new_spanned(
                &original,
                "primitive family cannot share a Rils declaration module",
            )
            .into_compile_error()
            .into();
        }
        return primitive::expand_definition(path, original);
    }
    export_module::expand_definition(path, original)
}

pub(crate) fn expand_metadata(input: TokenStream) -> TokenStream {
    let source = parse_macro_input!(input as DefinitionInput);
    if str_slice::is_str(&source.path) {
        return str_slice::expand_metadata(source.path, source.item);
    }
    if string::is_string(&source.path) {
        return string::expand_metadata(source.path, source.item);
    }
    if primitive::contains_mapping(&source.item) {
        return primitive::expand_metadata(source.path, source.item);
    }
    if structure::contains_struct(&source.item) {
        return structure::expand_metadata(source.path, source.item);
    }
    let definition = match Definition::parse(source.path, &source.item) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    match metadata_tokens(&definition) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

pub(crate) fn expand_source(input: TokenStream) -> TokenStream {
    let source = parse_macro_input!(input as DefinitionInput);
    if str_slice::is_str(&source.path) {
        return str_slice::expand_source(source.path, source.item);
    }
    if string::is_string(&source.path) {
        return string::expand_source(source.path, source.item);
    }
    if primitive::contains_mapping(&source.item) {
        return primitive::expand_source(source.path, source.item);
    }
    if structure::contains_struct(&source.item) {
        return structure::expand_source(source.path, source.item);
    }
    match Definition::parse(source.path, &source.item) {
        Ok(definition) => {
            let source = rils_source(&definition);
            quote!(#source).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}

pub(crate) fn expand_trait_impls(input: TokenStream) -> TokenStream {
    let source = parse_macro_input!(input as DefinitionInput);
    if str_slice::is_str(&source.path) {
        return str_slice::expand_trait_impls(source.path, source.item);
    }
    if string::is_string(&source.path) {
        return string::expand_trait_impls(source.path, source.item);
    }
    if primitive::contains_mapping(&source.item) {
        return primitive::expand_trait_impls(source.path, source.item);
    }
    if structure::contains_struct(&source.item) {
        return structure::expand_trait_impls(source.path, source.item);
    }
    let definition = match Definition::parse(source.path, &source.item) {
        Ok(definition) => definition,
        Err(error) => return error.into_compile_error().into(),
    };
    let (type_name, _) =
        declaration_identity(&definition.module, &definition.item.ident.to_string());
    let implementations =
        trait_impls::tokens(&type_name, &definition.traits, &definition.trait_impls);
    quote!(pub const TRAIT_IMPLS: &[crate::BuiltinTraitImpl] = #implementations;).into()
}

fn declaration_identity(module: &Path, name: &str) -> (String, Tokens) {
    let segments = module
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>();
    if segments.first().is_some_and(|segment| segment == "std") {
        let capability = segments[..segments.len() - 1].join("::");
        (
            format!("{capability}::{name}"),
            quote!(crate::BuiltinBackend::Host(#capability)),
        )
    } else {
        (name.to_owned(), quote!(crate::BuiltinBackend::Runtime))
    }
}

fn documentation(attributes: &[syn::Attribute]) -> String {
    attributes
        .iter()
        .filter_map(|attribute| {
            if !attribute.path().is_ident("doc") {
                return None;
            }
            let syn::Meta::NameValue(value) = &attribute.meta else {
                return None;
            };
            let syn::Expr::Lit(value) = &value.value else {
                return None;
            };
            let syn::Lit::Str(value) = &value.lit else {
                return None;
            };
            Some(value.value().trim().to_owned())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn expand_native(input: TokenStream) -> TokenStream {
    let source = parse_macro_input!(input as DefinitionInput);
    if str_slice::is_str(&source.path) {
        return str_slice::expand_native(source.path, source.item);
    }
    if string::is_string(&source.path) {
        return string::expand_native(source.path, source.item);
    }
    if primitive::contains_mapping(&source.item) {
        return primitive::expand_native(source.path, source.item);
    }
    if structure::contains_struct(&source.item) {
        return structure::expand_native(source.path, source.item);
    }
    let definition = match Definition::parse(source.path, &source.item) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    match native_tokens(&definition) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

pub(crate) fn registry_tokens(
    path: Path,
    module: ItemMod,
    cursors: &structure::cursor::Catalog,
) -> syn::Result<Option<Tokens>> {
    if str_slice::is_str(&path) {
        return str_slice::native_tokens(path, module).map(Some);
    }
    if string::is_string(&path) {
        return string::native_tokens(path, module).map(Some);
    }
    if primitive::contains_mapping(&module) {
        return primitive::registry_tokens(path, module);
    }
    if structure::contains_struct(&module) {
        return structure::registry_tokens(path, module, cursors);
    }
    let definition = Definition::parse(path, &module)?;
    if definition.methods.is_empty() && definition.factories.is_empty() {
        return Ok(None);
    }
    native_tokens(&definition).map(Some)
}

pub(crate) fn expand_layout(input: TokenStream) -> TokenStream {
    let source = parse_macro_input!(input as DefinitionInput);
    if string::is_string(&source.path) {
        return string::expand_layout(source.path, source.item);
    }
    if primitive::contains_mapping(&source.item) {
        return primitive::expand_layout(source.path, source.item);
    }
    if structure::contains_struct(&source.item) {
        return structure::expand_layout(source.path, source.item);
    }
    let definition = match Definition::parse(source.path, &source.item) {
        Ok(definition) => definition,
        Err(error) => return error.into_compile_error().into(),
    };
    if definition.item.ident != "Option" {
        return Error::new_spanned(
            &definition.item,
            "dynamic native layout generation currently supports Option<T>",
        )
        .into_compile_error()
        .into();
    }
    let variants = &definition.item.variants;
    if variants.len() != 2
        || variants[0].ident != "None"
        || !matches!(variants[0].fields, syn::Fields::Unit)
        || variants[1].ident != "Some"
        || !matches!(&variants[1].fields, syn::Fields::Unnamed(fields)
            if fields.unnamed.len() == 1
                && matches!(&fields.unnamed[0].ty, Type::Path(path) if path.path.is_ident("T")))
    {
        return Error::new_spanned(
            &definition.item,
            "dynamic Option layout requires exactly None and Some(T)",
        )
        .into_compile_error()
        .into();
    }
    quote! {
        pub fn layout(
            item: std::rc::Rc<rils_value::DynamicLayout>,
        ) -> Result<std::rc::Rc<rils_value::DynamicLayout>, String> {
            rils_value::DynamicLayout::option(item)
        }
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sum::supports_direct_bridge;
    use syn::{ImplItemFn, ItemEnum};

    #[test]
    fn native_bridge_eligibility_follows_the_method_signature() {
        let option: ItemEnum = syn::parse_quote!(
            pub enum Option<T> {
                Some(T),
                None,
            }
        );
        let result: ItemEnum = syn::parse_quote!(
            pub enum Result<T, E> {
                Ok(T),
                Err(E),
            }
        );
        let state_query: ImplItemFn = syn::parse_quote!(
            #[export_rils]
            pub fn is_some(&self) -> bool {
                true
            }
        );
        let extraction: ImplItemFn = syn::parse_quote!(
            #[export_rils]
            pub fn ok(self) -> Option<T> {
                loop {}
            }
        );
        let mutable: ImplItemFn = syn::parse_quote!(
            #[export_rils]
            pub fn take(&mut self) -> Self {
                loop {}
            }
        );
        let generic: ImplItemFn = syn::parse_quote!(
            #[export_rils]
            pub fn unwrap(self) -> T {
                loop {}
            }
        );
        let callback: ImplItemFn = syn::parse_quote!(
            #[export_rils]
            pub fn map<U>(self, transform: fn(T) -> U) -> Option<U> {
                loop {}
            }
        );
        assert!(supports_direct_bridge(&option, &state_query));
        assert!(supports_direct_bridge(&result, &state_query));
        assert!(supports_direct_bridge(&result, &extraction));
        assert!(supports_direct_bridge(&option, &mutable));
        assert!(supports_direct_bridge(&result, &generic));
        assert!(supports_direct_bridge(&option, &callback));
        let unsupported: ImplItemFn = syn::parse_quote!(
            #[export_rils]
            pub fn unknown(self) -> T {
                loop {}
            }
        );
        assert!(supports_direct_bridge(&option, &unsupported));

        let module: ItemMod = syn::parse_quote! {
            mod native {
                pub enum Option<T> { Some(T), None }
                impl<T> Option<T> {
                    #[export_rils]
                    pub fn take(&mut self) -> Self { loop {} }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::option), &module).unwrap();
        assert!(metadata_tokens(&definition).is_ok());

        let module: ItemMod = syn::parse_quote! {
            mod native {
                pub enum Option<T> { Some(T), None }
                impl<T> Option<T> {
                    #[export_rils]
                    pub fn extract_or(self, fallback: T) -> T { loop {} }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::option), &module).unwrap();
        let generated = native_tokens(&definition).unwrap().to_string();
        assert!(generated.contains("native_self . extract_or (argument_1)"));
        assert!(!generated.contains("option_result"));
        assert!(!generated.contains("materialize_native_sum"));
    }

    #[test]
    fn renamed_callbacks_generate_signature_driven_owned_calls() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                pub enum Option<T> { Some(T), None }
                impl<T> Option<T> {
                    #[export_rils]
                    pub fn transform<U, F>(self, callback: F) -> Option<U>
                    where F: FnOnce(T) -> U {
                        match self {
                            Self::Some(value) => Option::Some(callback(value)),
                            Self::None => Option::None,
                        }
                    }
                    #[export_rils]
                    pub fn select<F>(self, callback: F) -> Self
                    where F: FnOnce(&T) -> bool { loop {} }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::option), &module).unwrap();
        let generated = native_tokens(&definition).unwrap().to_string();
        assert!(generated.contains("native_self . __rils_try_transform"));
        assert!(generated.contains("native_self . __rils_try_select"));
        assert!(generated.contains("shared_argument"));
        assert!(!generated.contains("Operation"));
        assert!(!generated.contains("materialize_native_sum"));
        assert!(!generated.contains("Value :: Option"));
        assert!(!generated.contains("Value :: Result"));
        assert!(!generated.contains("arguments ["));
    }

    #[test]
    fn parses_native_definition_and_rejects_placeholder_body() {
        let valid: Tokens = r#"
            core::option;
            pub mod option {
                pub enum Option<T> { Some(T), None }
                impl<T> Option<T> {
                    #[export_rils]
                    pub fn is_some(&self) -> bool {
                        self.has_value()
                    }
                    fn has_value(&self) -> bool { matches!(self, Self::Some(_)) }
                }
            }
        "#
        .parse()
        .unwrap();
        let input: DefinitionInput = syn::parse2(valid).unwrap();
        let definition = Definition::parse(input.path, &input.item).unwrap();
        assert_eq!(definition.methods.len(), 1);
        assert_eq!(definition.methods[0].sig.ident, "is_some");
        assert!(metadata_tokens(&definition).is_ok());
        assert!(native_tokens(&definition).is_ok());

        let placeholder = quote! {
            core::option;
            pub mod option {
                pub enum Option<T> { Some(T), None }
                impl<T> Option<T> { #[export_rils] pub fn is_some(&self) -> bool {} }
            }
        };
        let input: DefinitionInput = syn::parse2(placeholder).unwrap();
        assert!(Definition::parse(input.path, &input.item).is_err());
    }

    #[test]
    fn helper_trait_impl_does_not_become_an_inherent_rils_method() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                pub enum Option<T> { Some(T), None }
                impl<T> Option<T> {
                    #[export_rils]
                    pub fn is_some(&self) -> bool { true }
                }
                impl<T> Clone for Option<T> {
                    fn clone(&self) -> Self { Self::None }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::option), &module).unwrap();
        assert_eq!(definition.methods.len(), 1);
        assert!(!rils_source(&definition).contains("fn clone"));
    }

    #[test]
    fn definition_without_exported_method_is_rejected() {
        let source = quote! {
            core::option;
            pub mod option {
                pub enum Option<T> { Some(T), None }
                impl<T> Option<T> { pub fn is_some(&self) -> bool { true } }
            }
        };
        let input: DefinitionInput = syn::parse2(source).unwrap();
        assert!(
            Definition::parse(input.path, &input.item)
                .err()
                .unwrap()
                .to_string()
                .contains("#[export_rils]")
        );
    }
}
