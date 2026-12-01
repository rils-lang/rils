use super::*;

#[test]
fn registry_rejects_overlapping_structural_sequence_mappings() {
    let file = syn::parse_file(include_str!("../../../rils_stdlib/src/stdlib/array.rs")).unwrap();
    let module = file
        .items
        .into_iter()
        .find_map(|item| match item {
            Item::Mod(module) => Some(module),
            _ => None,
        })
        .unwrap();
    let input = Input(vec![
        (syn::parse_quote!(core::first), module.clone()),
        (syn::parse_quote!(core::second), module),
    ]);
    let error = collect(input).unwrap_err().to_string();
    assert!(error.contains("overlapping structural"), "{error}");
}
use quote::ToTokens;
use syn::{Ident, punctuated::Punctuated};

fn exported(items: &[Item]) -> Vec<String> {
    let mut names = Vec::new();
    for item in items {
        let marked = match item {
            Item::Struct(item) => Some((&item.attrs, "rils_struct", &item.ident)),
            Item::Enum(item) => Some((&item.attrs, "rils_enum", &item.ident)),
            Item::Trait(item) => Some((&item.attrs, "rils_trait", &item.ident)),
            Item::Fn(item) => Some((&item.attrs, "rils_fn", &item.sig.ident)),
            _ => None,
        };
        if let Some((attrs, marker, name)) = marked
            && attrs.iter().any(|attr| attr.path().is_ident(marker))
        {
            names.push(format!("{marker}:{name}"));
        }
        if let Item::Macro(item) = item
            && (item.mac.path.is_ident("primitive_integer_family")
                || item.mac.path.is_ident("primitive_float_family"))
        {
            let primitives = item
                .mac
                .parse_body_with(Punctuated::<Ident, Token![,]>::parse_terminated)
                .unwrap();
            names.extend(primitives.iter().map(|name| format!("primitive:{name}")));
        }
    }
    names
}

struct MetadataInput(Item);

impl Parse for MetadataInput {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let _: Path = input.parse()?;
        input.parse::<Token![;]>()?;
        Ok(Self(input.parse()?))
    }
}

#[test]
fn every_marked_fixture_export_is_collected_once() {
    let fixture: syn::ItemMacro =
        syn::parse_str(include_str!("../fixtures/native_metadata_registry.rs")).unwrap();
    let input: Input = syn::parse2(fixture.mac.tokens).unwrap();
    let mut expected = input
        .0
        .iter()
        .flat_map(|(_, module)| exported(&module.content.as_ref().unwrap().1))
        .collect::<Vec<_>>();
    let output: syn::File = syn::parse2(collect(input).unwrap()).unwrap();
    let mut actual = Vec::new();
    let mut generated_modules = 0;
    for item in &output.items {
        let Item::Mod(module) = item else { continue };
        generated_modules += 1;
        let Item::Macro(metadata) = &module.content.as_ref().unwrap().1[0] else {
            panic!("generated module must consume the existing metadata exporter");
        };
        let MetadataInput(item) = syn::parse2(metadata.mac.tokens.clone()).unwrap();
        if let Item::Mod(definition) = item {
            let items = &definition.content.as_ref().unwrap().1;
            actual.extend(exported(items));
            assert!(!items.iter().any(|item| matches!(item,
                Item::Struct(item) if item.ident == "Hidden")));
        } else {
            actual.extend(exported(&[item]));
        }
    }
    expected.sort();
    actual.sort();
    assert_eq!(actual, expected);
    let Some(declarations) = output.items.iter().find_map(|item| match item {
        Item::Const(item) if item.ident == "DECLARATIONS" => Some(item),
        _ => None,
    }) else {
        panic!("metadata registry must expose the aggregate");
    };
    let syn::Expr::Macro(concat) = declarations.expr.as_ref() else {
        panic!("metadata groups must use the shared concatenation");
    };
    let groups = concat
        .mac
        .parse_body_with(Punctuated::<syn::Expr, Token![,]>::parse_terminated)
        .unwrap();
    assert_eq!(groups.len(), generated_modules);
    let exports = output
        .items
        .iter()
        .find_map(|item| match item {
            Item::Const(item) if item.ident == "TRAIT_EXPORTS" => Some(item),
            _ => None,
        })
        .unwrap();
    assert!(
        exports
            .expr
            .to_token_stream()
            .to_string()
            .contains("\"core::fixture\" , \"Inspect\"")
    );
}

#[test]
fn empty_registry_emits_an_empty_declaration_group() {
    let output: syn::File = syn::parse2(collect(Input(Vec::new())).unwrap()).unwrap();
    assert_eq!(output.items.len(), 6);
    let Item::Const(declarations) = &output.items[0] else {
        unreachable!()
    };
    let syn::Expr::Macro(concat) = declarations.expr.as_ref() else {
        unreachable!()
    };
    assert!(concat.mac.tokens.is_empty());
}

#[test]
fn source_impl_registry_is_declaration_driven_and_rejects_duplicates() {
    let module: ItemMod = syn::parse_str(include_str!("../fixtures/source_impl.rs")).unwrap();
    let entry = (syn::parse_quote!(core::fixture), module);
    let output = collect(Input(vec![entry.clone()])).unwrap().to_string();
    assert!(output.contains("IMPL_DECLARATIONS"));
    assert!(output.contains("core::fixture::impl<I:Iterator>IntoIteratorforI{}"));
    assert!(output.contains("fn into_iter (self) -> I"));
    assert!(collect(Input(vec![entry.clone(), entry])).is_err());
}

#[test]
fn receiver_callback_requirements_follow_context_receiver() {
    let input: Input = syn::parse_quote! {
        core::example;
        mod example {
            #[rils_trait]
            pub trait Example: ::core::fmt::Debug {
                #[rils_context(crate::call)]
                #[rils_callback_receiver(core::other::Visit, visit, 0)]
                fn apply(&self);
            }
        }
    };
    let output: syn::File = syn::parse2(collect(input).unwrap()).unwrap();
    let receiver = output
        .items
        .iter()
        .find_map(|item| match item {
            Item::Const(item) if item.ident == "RECEIVER_CALLBACK_REQUIREMENTS" => Some(item),
            _ => None,
        })
        .unwrap();
    assert!(
        receiver
            .expr
            .to_token_stream()
            .to_string()
            .contains("\"Example::apply\" , \"core::other::Visit\" , \"visit\" , 0")
    );
    let generic = output
        .items
        .iter()
        .find_map(|item| match item {
            Item::Const(item) if item.ident == "CALLBACK_REQUIREMENTS" => Some(item),
            _ => None,
        })
        .unwrap();
    assert!(
        !generic
            .expr
            .to_token_stream()
            .to_string()
            .contains("Example::apply")
    );

    let no_context: Input = syn::parse_quote! {
        core::example;
        mod example {
            #[rils_trait]
            pub trait Example: ::core::fmt::Debug {
                #[rils_callback_receiver(core::other::Visit, visit, 0)]
                fn apply(&self);
            }
        }
    };
    assert!(
        collect(no_context)
            .unwrap_err()
            .to_string()
            .contains("context")
    );
    for index in [1, 2] {
        let input: Input = syn::parse2(quote! {
            core::example;
            mod example {
                #[rils_trait]
                pub trait Example: ::core::fmt::Debug {
                    #[rils_context(crate::call)]
                    #[rils_callback_receiver(core::other::Visit, visit, #index)]
                    fn apply(&self, arg: i32);
                }
            }
        })
        .unwrap();
        let error = collect(input).unwrap_err().to_string();
        assert!(
            error.contains(if index == 1 {
                "method receiver"
            } else {
                "out of bounds"
            }),
            "{error}"
        );
    }
}

#[test]
fn callback_requirements_are_collected_and_validate_the_argument_index() {
    let input: Input = syn::parse_quote! {
        core::example;
        mod example {
            #[rils_trait]
            pub trait Example: ::core::fmt::Debug {
                #[rils_context(crate::call)]
                #[rils_callback(core::other::Visit, visit, 1)]
                fn apply<H>(&self, state: &mut H);
            }
        }
    };
    let tokens = collect(input).unwrap().to_string();
    assert!(
        tokens.contains("\"Example::apply\" , \"core::other::Visit\" , \"visit\" , 1"),
        "{tokens}"
    );
    let invalid: Input = syn::parse_quote! {
        core::example;
        mod example {
            #[rils_trait]
            pub trait Example: ::core::fmt::Debug {
                #[rils_context(crate::call)]
                #[rils_callback(core::other::Visit, visit, 2)]
                fn apply<H>(&self, state: &mut H);
            }
        }
    };
    assert!(
        collect(invalid)
            .unwrap_err()
            .to_string()
            .contains("out of bounds")
    );
}

#[test]
fn fixed_callback_requirements_follow_sequence_method_declarations() {
    let input: Input = syn::parse_quote! {
        core::fixture;
        mod native {
            #[rils_struct]
            pub struct Bag<T>(T);
            impl<T> Bag<T> {
                #[export_rils]
                #[rils_sequence_context(crate::run)]
                #[rils_callback_fixed(core::fixture::Visit, visit, core::fixture::State)]
                fn inspect(&self) {}
            }
        }
    };
    let output = collect(input).unwrap().to_string();
    assert!(output.contains("\"core::fixture::bag::inspect\" , \"core::fixture::Visit\" , \"visit\" , \"core::fixture::State\""), "{output}");

    let invalid: Input = syn::parse_quote! {
        core::fixture;
        mod native {
            #[rils_struct]
            pub struct Bag<T>(T);
            impl<T> Bag<T> {
                #[export_rils]
                #[rils_callback_fixed(core::fixture::Visit, visit, core::fixture::State)]
                fn inspect(&self) {}
            }
        }
    };
    assert!(
        collect(invalid)
            .unwrap_err()
            .to_string()
            .contains("sequence context")
    );
}

#[test]
fn receiver_callback_requirements_follow_exported_sequence_methods() {
    let input: Input = syn::parse_quote! {
        core::fixture;
        mod native {
            #[rils_struct]
            pub struct Bag<T>(T);
            impl<T> Bag<T> {
                #[export_rils]
                #[rils_sequence_context(crate::run)]
                #[rils_callback_receiver(core::fixture::Visit, visit, 0)]
                fn inspect(&self) {}
            }
        }
    };
    let output = collect(input).unwrap().to_string();
    assert!(
        output
            .contains("\"core::fixture::bag::inspect\" , \"core::fixture::Visit\" , \"visit\" , 0"),
        "{output}"
    );

    let missing_context: Input = syn::parse_quote! {
        core::fixture;
        mod native {
            #[rils_struct]
            pub struct Bag<T>(T);
            impl<T> Bag<T> {
                #[export_rils]
                #[rils_callback_receiver(core::fixture::Visit, visit, 0)]
                fn inspect(&self) {}
            }
        }
    };
    assert!(
        collect(missing_context)
            .unwrap_err()
            .to_string()
            .contains("context")
    );
    let missing_export: Input = syn::parse_quote! {
        core::fixture;
        mod native {
            #[rils_struct]
            pub struct Bag<T>(T);
            impl<T> Bag<T> {
                #[rils_sequence_context(crate::run)]
                #[rils_callback_receiver(core::fixture::Visit, visit, 0)]
                fn inspect(&self) {}
            }
        }
    };
    assert!(
        collect(missing_export)
            .unwrap_err()
            .to_string()
            .contains("exported")
    );
}
