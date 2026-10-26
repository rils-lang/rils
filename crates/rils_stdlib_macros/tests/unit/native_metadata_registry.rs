use super::*;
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
    let Item::Const(declarations) = output.items.last().unwrap() else {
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
}

#[test]
fn empty_registry_emits_an_empty_declaration_group() {
    let output: syn::File = syn::parse2(collect(Input(Vec::new())).unwrap()).unwrap();
    assert_eq!(output.items.len(), 1);
    let Item::Const(declarations) = &output.items[0] else {
        unreachable!()
    };
    let syn::Expr::Macro(concat) = declarations.expr.as_ref() else {
        unreachable!()
    };
    assert!(concat.mac.tokens.is_empty());
}
