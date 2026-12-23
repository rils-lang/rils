//! Numeric family entry points; parsing, metadata, calls, and layouts live separately.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use syn::{Ident, ImplItemFn, Item, ItemImpl, ItemMod, Path};

mod arithmetic;
mod associated;
mod declarations;
mod definition;
mod input;
mod instances;
mod layout;
mod native;
mod storage;
mod trait_calls;

struct Mapping {
    primitive: Ident,
}

struct ExportedMethod {
    method: ImplItemFn,
    instances: Option<Vec<Ident>>,
}

impl ExportedMethod {
    fn applies(&self, mapping: &Mapping) -> bool {
        self.instances
            .as_ref()
            .is_none_or(|names| names.contains(&mapping.primitive))
    }

    fn is_instance_specific(&self) -> bool {
        self.instances.is_some()
    }
}

struct Definition {
    path: Path,
    float: bool,
    family: Vec<Mapping>,
    module: ItemMod,
    methods: Vec<ExportedMethod>,
    traits: Vec<Path>,
    exported_impls: Vec<ItemImpl>,
}

pub(super) fn contains_mapping(module: &ItemMod) -> bool {
    module.content.as_ref().is_some_and(|(_, items)| {
        items.iter().any(|item| matches!(item, Item::Macro(item) if item.mac.path.is_ident("primitive_integer_family") || item.mac.path.is_ident("primitive_float_family")))
    })
}

pub(super) fn expand_definition(path: Path, module: ItemMod) -> TokenStream {
    definition::expand_definition(path, module)
}

pub(super) fn expand_metadata(path: Path, module: ItemMod) -> TokenStream {
    declarations::expand_metadata(path, module)
}

pub(super) fn expand_source(path: Path, module: ItemMod) -> TokenStream {
    declarations::expand_source(path, module)
}

pub(super) fn expand_trait_impls(path: Path, module: ItemMod) -> TokenStream {
    declarations::expand_trait_impls(path, module)
}

pub(super) fn expand_native(path: Path, module: ItemMod) -> TokenStream {
    native::expand_native(path, module)
}

pub(super) fn expand_layout(path: Path, module: ItemMod) -> TokenStream {
    layout::expand_layout(path, module)
}

pub(super) fn registry_tokens(path: Path, module: ItemMod) -> syn::Result<Option<Tokens>> {
    trait_calls::registry_tokens(path, module)
}

#[cfg(test)]
mod tests {
    use super::*;
    use definition::replace_ident;
    use quote::{format_ident, quote};

    #[test]
    fn family_can_include_i32_without_a_special_template_mapping() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                primitive_integer_family!(i32);
                impl<TNum> Number<TNum> {
                    #[export_rils]
                    pub fn wrapping_add(self, other: Self) -> Self {
                        Self(self.0.wrapping_add(other.0))
                    }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::integer), module).unwrap();
        let source = definition.rils_source();
        assert!(source.contains("impl i32"));
        assert!(source.contains("wrapping_add"));
        assert!(!source.contains("struct Number"));
        assert!(!source.contains("export_rils"));
    }

    #[test]
    fn family_mapping_reuses_rust_method_body_without_rils_wrapper_types() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                primitive_integer_family!(i8, i32, u8);
                impl<TNum> Number<TNum> {
                    #[export_rils]
                    pub fn wrapping_add(self, other: Self) -> Self {
                        Self(self.0.wrapping_add(other.0))
                    }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::integer), module).unwrap();
        let source = definition.rils_source();
        assert!(source.contains("impl i8"));
        assert!(source.contains("impl i32"));
        assert!(source.contains("impl u8"));
        assert!(!source.contains("struct Number"));
        let cloned = replace_ident(
            quote!(Self(TNum::MAX)),
            &format_ident!("TNum"),
            &format_ident!("i8"),
        );
        assert!(cloned.to_string().contains("i8 :: MAX"));
    }

    #[test]
    fn integer_variants_follow_primitive_names() {
        for (primitive, variant) in [
            ("i8", "I8"),
            ("i32", "I32"),
            ("isize", "Isize"),
            ("u128", "U128"),
            ("usize", "Usize"),
        ] {
            let mapping = Mapping {
                primitive: format_ident!("{primitive}"),
            };
            assert_eq!(mapping.variant().to_string(), variant);
        }
    }

    #[test]
    fn unsupported_trait_signatures_report_an_error_without_silent_member_loss() {
        for signature in [
            syn::parse_quote!(fn make(&self) -> Self),
            syn::parse_quote!(fn make<T>() -> Self),
            syn::parse_quote!(fn make() -> u32),
            syn::parse_quote!(fn make(value: string) -> Self),
            syn::parse_quote!(fn make(value: &Self) -> Self),
        ] {
            let mut implementation: ItemImpl = syn::parse_quote! {
                #[rils_impl]
                impl<TNum> Factory for Number<TNum> {
                    fn make() -> Self { Self(1 as TNum) }
                }
            };
            let syn::ImplItem::Fn(method) = &mut implementation.items[0] else {
                unreachable!()
            };
            method.sig = signature;
            assert!(trait_calls::validate(&implementation).is_err());
        }
    }
}
