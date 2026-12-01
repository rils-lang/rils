//! Aggregate existing native bridges from the exported standard-library declarations.

use std::collections::BTreeSet;

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::{ToTokens, format_ident, quote};
use syn::{
    Item,
    parse::{Parse, ParseStream},
    parse_macro_input,
};

use crate::decl_rils::{self, export_module::NativeDeclaration};

pub(crate) fn expand(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as Input);
    collect(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

struct Input {
    modules: Vec<(syn::Path, syn::ItemMod)>,
}

impl Parse for Input {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut modules = Vec::new();
        while !input.is_empty() {
            let path = input.parse()?;
            input.parse::<syn::Token![;]>()?;
            modules.push((path, input.parse()?));
        }
        Ok(Self { modules })
    }
}

fn collect(input: Input) -> syn::Result<Tokens> {
    let mut registry = Registry {
        cursors: decl_rils::structure::cursor::Catalog::from_modules(&input.modules)?,
        ..Registry::default()
    };
    for (path, module) in input.modules {
        registry.add_module(&path, &module)?;
    }
    Ok(registry.tokens())
}

struct Bridge {
    name: syn::Ident,
    tokens: Tokens,
    functions: BTreeSet<String>,
}

#[derive(Default)]
struct Registry {
    bridges: Vec<Bridge>,
    context_functions: BTreeSet<String>,
    cursors: decl_rils::structure::cursor::Catalog,
}

struct ContextEntry {
    function: syn::Path,
    handler: syn::Path,
}

impl Parse for ContextEntry {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let function = input.parse()?;
        input.parse::<syn::Token![,]>()?;
        let handler = input.parse()?;
        if !input.is_empty() {
            return Err(input.error("unexpected tokens in context entry"));
        }
        Ok(Self { function, handler })
    }
}

impl Registry {
    fn add_module(&mut self, path: &syn::Path, module: &syn::ItemMod) -> syn::Result<()> {
        for attribute in module
            .attrs
            .iter()
            .filter(|attr| attr.path().is_ident("rils_context_entry"))
        {
            let ContextEntry { function, handler } = attribute.parse_args()?;
            let function = function.to_token_stream().to_string().replace(' ', "");
            if !self.context_functions.insert(function.clone()) {
                return Err(syn::Error::new_spanned(
                    attribute,
                    "duplicate context function entry",
                ));
            }
            let tokens = quote! {
                #[derive(Clone, Copy)]
                pub struct ContextEntry(Option<&'static rils_builtins::BuiltinEntry>);
                impl ContextEntry {
                    pub fn call<C: rils_native::NativeCallContext>(self, arguments: &[C::Value], context: &mut C) -> Result<C::Value, C::Error> {
                        if let Some(entry) = self.0
                            && !(entry.min_arity..=entry.max_arity).contains(&arguments.len()) {
                            return Err(format!("{} expects {}..={} arguments, found {}", #function, entry.min_arity, entry.max_arity, arguments.len()).into());
                        }
                        #handler(context, arguments)
                    }
                }
                pub fn link_context_symbol(symbol: &str) -> Option<ContextEntry> {
                    let declaration = rils_builtins::builtin_function(#function)?;
                    (declaration.native_symbol.unwrap_or(declaration.path) == symbol)
                        .then_some(ContextEntry(declaration.entry.as_ref()))
                }
                pub fn is_context_symbol(symbol: &str) -> bool { link_context_symbol(symbol).is_some() }
                pub fn call_context_symbol<C: rils_native::NativeCallContext>(symbol: &str, arguments: &[C::Value], context: &mut C) -> Option<Result<C::Value, C::Error>> {
                    Some(link_context_symbol(symbol)?.call(arguments, context))
                }
            };
            self.bridges.push(Bridge {
                name: format_ident!("__native_bridge_{}", self.bridges.len()),
                tokens,
                functions: [
                    "is_context_symbol".to_owned(),
                    "call_context_symbol".to_owned(),
                ]
                .into_iter()
                .collect(),
            });
        }
        for declaration in decl_rils::export_module::native_declarations(path, module)? {
            let tokens = match declaration {
                NativeDeclaration::Type { path, module } => {
                    decl_rils::registry_tokens(path, module, &self.cursors)?
                }
                NativeDeclaration::Function { path, function } => {
                    decl_rils::function_definition::registry_tokens(path, *function)?
                }
                NativeDeclaration::Trait { path, item } => {
                    decl_rils::trait_definition::registry_tokens(path, *item)?
                }
            };
            let Some(tokens) = tokens else { continue };
            // Capabilities come from the bridge itself, so adding a supported
            // declaration never needs another owner or entry-point catalogue.
            let syntax: syn::File = syn::parse2(tokens.clone())?;
            let functions = syntax
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Fn(item) if matches!(item.vis, syn::Visibility::Public(_)) => {
                        Some(item.sig.ident.to_string())
                    }
                    _ => None,
                })
                .collect();
            self.bridges.push(Bridge {
                name: format_ident!("__native_bridge_{}", self.bridges.len()),
                tokens,
                functions,
            });
        }
        Ok(())
    }

    fn with(&self, function: &str) -> impl Iterator<Item = &Bridge> {
        self.bridges
            .iter()
            .filter(move |bridge| bridge.functions.contains(function))
    }

    fn tokens(&self) -> Tokens {
        let modules = self.bridges.iter().map(|bridge| {
            let name = &bridge.name;
            let tokens = &bridge.tokens;
            quote!(mod #name { #tokens })
        });
        let borrowed: Vec<_> = self
            .with("call_symbol")
            .map(|bridge| &bridge.name)
            .collect();
        let cursors = self
            .with("cursor_descriptor")
            .map(|bridge| &bridge.name)
            .collect::<Vec<_>>();
        let cursor_registry = (!cursors.is_empty()).then(|| quote! {
            pub fn cursor_item_type(ty: &crate::Type) -> Option<crate::Type> {
                #(if let Some(item) = #cursors::cursor_item_type(ty) { return Some(item); })*
                None
            }

            pub fn cursor_descriptor(ty: &crate::Type) -> Option<Result<std::rc::Rc<crate::value::NativeType>, String>> {
                #(if let Some(descriptor) = #cursors::cursor_descriptor(ty) { return Some(descriptor); })*
                None
            }
        });
        let contextual = self
            .with("call_context_symbol")
            .map(|bridge| &bridge.name)
            .collect::<Vec<_>>();
        let contextual_owned = self
            .with("call_context_owned_symbol")
            .map(|bridge| &bridge.name)
            .collect::<Vec<_>>();
        let owned = self
            .with("call_owned_symbol")
            .map(|bridge| &bridge.name)
            .collect::<Vec<_>>();
        let constructors = self
            .with("call_constructor_symbol")
            .map(|bridge| &bridge.name)
            .collect::<Vec<_>>();
        let callbacks: Vec<_> = self
            .with("call_callback_symbol")
            .map(|bridge| &bridge.name)
            .collect();
        let linked_context = context_table(&contextual, false);
        let linked_owned_context = context_table(&contextual_owned, true);
        quote! {
            #(#modules)*

            #cursor_registry
            #linked_context
            #linked_owned_context

            pub(super) type Borrowed = fn(&[crate::Value]) -> Result<crate::Value, String>;
            pub(super) type Owned = fn(Vec<crate::Value>, &crate::runtime_builtins::NativeOwnedContext) -> Result<crate::Value, String>;
            pub(super) type Constructor = fn(Vec<crate::Value>, &crate::runtime_builtins::NativeOwnedContext, Option<&crate::Type>) -> Result<crate::Value, String>;
            pub(super) type Callback<E> = fn(Vec<crate::Value>, &crate::runtime_builtins::NativeOwnedContext, Option<&crate::Type>, &mut crate::runtime_builtins::NativeCallback<'_, E>) -> Result<crate::Value, crate::runtime_builtins::NativeCallError<E>>;
            pub(super) fn link_symbol(symbol: &str) -> Option<Borrowed> {
                #(
                    if let Some(call) = #borrowed::link_symbol(symbol) { return Some(call); }
                )*
                None
            }
            pub(super) fn link_owned_symbol(symbol: &str) -> Option<Owned> {
                #(if let Some(call) = #owned::link_owned_symbol(symbol) { return Some(call); })*
                None
            }
            pub(super) fn link_constructor_symbol(symbol: &str) -> Option<Constructor> {
                #(if let Some(call) = #constructors::link_constructor_symbol(symbol) { return Some(call); })*
                None
            }
            pub(super) fn link_callback_symbol<E>(symbol: &str) -> Option<Callback<E>> {
                #(if let Some(call) = #callbacks::link_callback_symbol(symbol) { return Some(call); })*
                None
            }

            pub fn is_context_symbol(symbol: &str) -> bool {
                false #(|| #contextual::is_context_symbol(symbol))*
            }
            pub fn call_context_symbol<C: rils_native::NativeCallContext>(symbol: &str, arguments: &[C::Value], context: &mut C) -> Option<Result<C::Value, C::Error>> {
                #(if #contextual::is_context_symbol(symbol) { return #contextual::call_context_symbol(symbol, arguments, context); })*
                None
            }

            pub fn is_context_owned_symbol(symbol: &str) -> bool {
                false #(|| #contextual_owned::is_context_owned_symbol(symbol))*
            }
            pub fn call_context_owned_symbol<C: rils_native::NativeCallContext>(symbol: &str, arguments: Vec<C::Value>, context: &mut C) -> Option<Result<C::Value, C::Error>> {
                #(if #contextual_owned::is_context_owned_symbol(symbol) { return #contextual_owned::call_context_owned_symbol(symbol, arguments, context); })*
                None
            }

            fn call_declared_symbol(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
                #(if let Some(result) = #borrowed::call_symbol(symbol, arguments) { return Some(result); })*
                None
            }

            pub fn is_owned_symbol(symbol: &str) -> bool {
                false #(|| #owned::is_owned_symbol(symbol))*
            }

            pub fn call_owned_symbol(symbol: &str, arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext) -> Option<Result<crate::Value, String>> {
                if crate::runtime_builtins::requires_native_callback(symbol) {
                    return Some(Err("native callback context is unavailable".into()));
                }
                #(if #owned::is_owned_symbol(symbol) { return #owned::call_owned_symbol(symbol, arguments, context); })*
                None
            }

            pub fn is_constructor_symbol(symbol: &str) -> bool {
                false #(|| #constructors::is_constructor_symbol(symbol))*
            }

            pub fn call_constructor_symbol(symbol: &str, arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>) -> Option<Result<crate::Value, String>> {
                #(if #constructors::is_constructor_symbol(symbol) { return #constructors::call_constructor_symbol(symbol, arguments, context, expected); })*
                None
            }

            pub fn call_callback_symbol<E>(symbol: &str, arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>, callback: &mut crate::runtime_builtins::NativeCallback<'_, E>) -> Option<Result<crate::Value, crate::runtime_builtins::NativeCallError<E>>> {
                #(if #callbacks::is_callback_symbol(symbol) { return #callbacks::call_callback_symbol(symbol, arguments, context, expected, callback); })*
                None
            }
        }
    }
}

/// Preserve the declaration-selected method across calls with different context lifetimes.
fn context_table(modules: &[&syn::Ident], owned: bool) -> Tokens {
    let (entry, link, arguments) = if owned {
        (
            format_ident!("OwnedContextEntry"),
            format_ident!("link_context_owned_symbol"),
            quote!(Vec<C::Value>),
        )
    } else {
        (
            format_ident!("ContextEntry"),
            format_ident!("link_context_symbol"),
            quote!(&[C::Value]),
        )
    };
    let cases: Vec<_> = (0..modules.len())
        .map(|i| format_ident!("Bridge{i}"))
        .collect();
    quote! {
        #[derive(Clone, Copy)]
        pub(super) enum #entry { #(#cases(#modules::#entry)),* }
        impl #entry {
            pub(super) fn call<C: rils_native::NativeCallContext>(self, arguments: #arguments, context: &mut C) -> Result<C::Value, C::Error> {
                match self { #(Self::#cases(method) => method.call(arguments, context)),* }
            }
        }
        pub(super) fn #link(symbol: &str) -> Option<#entry> {
            #(if let Some(method) = #modules::#link(symbol) { return Some(#entry::#cases(method)); })*
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_outputs_resolve_across_modules_before_native_calls_are_generated() {
        let sources = [
            include_str!("../tests/fixtures/cursor_sequence.rs"),
            include_str!("../tests/fixtures/cursor_storage.rs"),
        ];
        for order in [[0, 1], [1, 0]] {
            let definitions = order.into_iter().map(|index| {
                crate::registry_sources::definition_tokens(
                    &syn::parse_file(sources[index]).unwrap(),
                )
                .unwrap()
            });
            let input: Input = syn::parse2(quote!(#(#definitions)*)).unwrap();
            let generated = collect(input).unwrap();
            syn::parse2::<syn::File>(generated.clone()).unwrap();
            let generated = generated.to_string();
            assert!(!generated.contains("compile_error"), "{generated}");
            assert!(generated.contains("with_borrowed_sequence"));
            assert!(generated.contains("with_owned_sequence"));
            assert!(generated.contains("cursor_descriptor"));
            assert!(generated.contains("Traversal"));
            assert!(!generated.contains("indexed_iter"));
        }
        let definitions =
            crate::registry_sources::definition_tokens(&syn::parse_file(sources[0]).unwrap())
                .unwrap();
        let generated = collect(syn::parse2(definitions).unwrap())
            .unwrap()
            .to_string();
        assert!(
            generated.contains("compile_error"),
            "undeclared cursor must not be guessed from its shape"
        );
    }

    #[test]
    fn mixed_exports_aggregate_their_generated_entry_points_without_an_owner_catalogue() {
        let file =
            syn::parse_file(include_str!("../tests/fixtures/native_call_registry.rs")).unwrap();
        let definitions = crate::registry_sources::definition_tokens(&file).unwrap();
        let exported = definitions.to_string();
        assert!(exported.contains("trait Marker"));
        assert!(exported.contains("primitive_integer_family"));
        let input: Input = syn::parse2(definitions).unwrap();
        assert_eq!(input.modules.len(), 4);
        let mut registry = Registry::default();
        for (path, module) in input.modules {
            registry.add_module(&path, &module).unwrap();
        }
        assert_eq!(registry.bridges.len(), 5);
        assert_eq!(registry.with("call_symbol").count(), 2);
        assert_eq!(registry.with("call_owned_symbol").count(), 2);
        assert_eq!(registry.with("call_constructor_symbol").count(), 4);
        assert_eq!(registry.with("call_callback_symbol").count(), 1);
        let generated = registry.tokens().to_string();
        for symbol in [
            "core::fixture::parcel::pack",
            "core::fixture::parcel::extract",
            "core::fixture::parcel::count",
            "core::fixture::parcel::next",
            "core::fixture::empty::make",
            "core::fixture::inspect",
            "core::integer::i16::Default::default",
            "core::integer::u32::Default::default",
            "core::float::f32::Default::default",
        ] {
            assert!(generated.contains(symbol), "missing {symbol}");
        }
        assert!(!generated.contains("hidden"));
        syn::parse2::<syn::File>(registry.tokens()).unwrap();
    }

    #[test]
    fn primitive_families_only_aggregate_methods_outside_the_intrinsic_bridge() {
        let file =
            syn::parse_file(include_str!("../tests/fixtures/native_call_registry.rs")).unwrap();
        let definitions = crate::registry_sources::definition_tokens(&file).unwrap();
        let input: Input = syn::parse2(definitions).unwrap();
        for (path, mut module) in input.modules {
            if !matches!(module.ident.to_string().as_str(), "primitives" | "floats") {
                continue;
            }
            let mut registry = Registry::default();
            registry.add_module(&path, &module).unwrap();
            let [bridge] = registry.bridges.as_slice() else {
                panic!("each numeric family must produce one aggregate bridge");
            };
            assert!(bridge.functions.contains("is_constructor_symbol"));
            assert!(bridge.functions.contains("call_constructor_symbol"));
            assert!(!bridge.functions.contains("call_symbol"));
            let generated = bridge.tokens.to_string();
            assert!(!generated.contains("::wrapping_add"));
            assert!(!generated.contains("::abs"));

            // The legacy intrinsic methods stay available through their existing
            // registration; an unmarked Rust trait impl must not add a bridge.
            for item in &mut module.content.as_mut().unwrap().1 {
                if let Item::Impl(implementation) = item {
                    implementation
                        .attrs
                        .retain(|attribute| !attribute.path().is_ident("rils_impl"));
                }
            }
            let mut registry = Registry::default();
            registry.add_module(&path, &module).unwrap();
            assert!(registry.bridges.is_empty());
        }
    }

    #[test]
    fn invalid_supported_bridge_is_reported_instead_of_silently_omitted() {
        let module = syn::parse_quote! {
            mod native {
                #[rils_struct]
                #[rils_native(opaque, rils_stdlib::stdlib::fixture::Parcel)]
                pub struct Parcel<T>(std::boxed::Box<T>);
                impl<T> Parcel<T> {
                    #[export_rils]
                    pub fn change(&mut self) { todo!() }
                }
            }
        };
        let error = Registry::default()
            .add_module(&syn::parse_quote!(core::fixture), &module)
            .unwrap_err();
        assert!(error.to_string().contains("opaque"), "{error}");
    }

    #[test]
    fn contextual_trait_methods_are_collected_from_their_declarations() {
        let module = syn::parse_quote! {
            mod native {
                #[rils_trait]
                pub trait Probe: ::fixture::Probe {
                    #[rils_context(fixture::dispatch)]
                    fn apply(&self, other: &Self) -> bool;
                }
            }
        };
        let mut registry = Registry::default();
        registry
            .add_module(&syn::parse_quote!(core::fixture), &module)
            .unwrap();
        assert_eq!(registry.with("call_context_symbol").count(), 1);
        let generated = registry.tokens().to_string();
        assert!(generated.contains("Probe::apply"));
        assert!(generated.contains("fixture :: dispatch"));
        syn::parse2::<syn::File>(registry.tokens()).unwrap();
    }

    #[test]
    fn internal_context_entry_resolves_symbol_from_the_language_declaration() {
        let module: syn::ItemMod = syn::parse_quote! {
            #[rils_context_entry(clone, fixture::structural_clone)]
            mod native {}
        };
        let mut registry = Registry::default();
        registry
            .add_module(&syn::parse_quote!(core::fixture), &module)
            .unwrap();
        assert_eq!(registry.with("call_context_symbol").count(), 1);
        let generated = registry.tokens().to_string();
        assert!(generated.contains("builtin_function (\"clone\")"));
        assert!(generated.contains("fixture :: structural_clone"));
        assert!(!generated.contains("core::clone::structural_clone"));
        syn::parse2::<syn::File>(registry.tokens()).unwrap();
        assert!(
            registry
                .add_module(&syn::parse_quote!(core::fixture), &module)
                .is_err()
        );
    }
}
