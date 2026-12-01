use super::*;

#[test]
fn trait_impl_targets_fundamental_marker_is_validated_and_stripped() {
    let fixture = syn::parse_file(include_str!("../fixtures/fundamental.rs")).unwrap();
    for item in fixture.items {
        let Item::Mod(module) = item else {
            panic!("fixture module");
        };
        let name = module.ident.to_string();
        let result = expand_with_layouts(syn::parse_quote!(core::fixture), module, true);
        if name == "valid" {
            let generated: syn::File = syn::parse2(result.unwrap()).unwrap();
            let module = generated
                .items
                .iter()
                .find_map(|item| match item {
                    Item::Mod(module) if module.ident == "valid" => Some(module),
                    _ => None,
                })
                .unwrap();
            for item in &module.content.as_ref().unwrap().1 {
                if let Item::Struct(item) = item {
                    assert!(
                        item.attrs
                            .iter()
                            .all(|attr| !attr.path().is_ident("rils_fundamental"))
                    );
                }
            }
        } else {
            assert!(result.is_err(), "{name}");
        }
    }
}

#[test]
fn derive_field_requirements_accept_nonempty_trait_paths() {
    let marker =
        syn::parse_str::<DeriveMarker>("Marker, fields(core::cmp::Eq, core::hash::Hash)").unwrap();
    assert_eq!(marker.name, "Marker");
    assert_eq!(marker.fields.len(), 2);
    assert!(syn::parse_str::<DeriveMarker>("Marker, fields()").is_err());
    assert!(syn::parse_str::<DeriveMarker>("Marker, other(Eq)").is_err());
    assert!(syn::parse_str::<DeriveMarker>("Marker, fields(Eq), fields(Hash)").is_err());
}

#[test]
fn exported_path_uses_snake_case_type_name() {
    assert_eq!(snake_case("BinaryHeap"), "binary_heap");
    assert_eq!(snake_case("VecDeque"), "vec_deque");
    assert_eq!(snake_case("I32"), "i32");
    assert_eq!(snake_case("BTreeMap"), "btree_map");
}

#[test]
fn supported_storage_generates_layout_registration_only_for_exported_type() {
    let module: ItemMod = syn::parse_quote! {
        mod native {
            #[rils_struct]
            pub struct Vec<T, #[rils_storage(sequence, crate::Vec, backend = rils_stdlib::storage::Contiguous)] S = std::vec::Vec<T>>(S, std::marker::PhantomData<T>);
            #[rils_struct]
            #[rils_layout(independent)]
            pub struct Iter<T>(std::vec::IntoIter<T>);
        }
    };
    let generated = expand_with_layouts(syn::parse_quote!(core::collections), module, true)
        .unwrap()
        .to_string();
    assert!(generated.contains("NATIVE_LAYOUT_VEC"));
    assert!(!generated.contains("NATIVE_LAYOUT_ITER"));
}

#[test]
fn opaque_markers_generate_layout_and_element_registrations_and_are_stripped() {
    let fixture = syn::parse_file(include_str!("../fixtures/opaque_storage.rs")).unwrap();
    let module = fixture
        .items
        .into_iter()
        .find_map(|item| match item {
            Item::Mod(module) => Some(module),
            _ => None,
        })
        .unwrap();
    let generated = expand_with_layouts(syn::parse_quote!(core::fixture), module, true).unwrap();
    let emitted: syn::File = syn::parse2(generated).unwrap();
    let constants = emitted
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Const(item) => Some(item.ident.to_string()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    for name in ["ENVELOPE", "SHAREDPAIR", "TICKET"] {
        assert!(constants.contains(&format!("NATIVE_LAYOUT_{name}")));
        assert!(constants.contains(&format!("NATIVE_ELEMENT_{name}")));
    }
    let native = emitted
        .items
        .iter()
        .find_map(|item| match item {
            Item::Mod(module) if module.ident == "native" => Some(module),
            _ => None,
        })
        .unwrap();
    for item in &native.content.as_ref().unwrap().1 {
        if let Item::Struct(item) = item {
            assert!(!has_attr(&item.attrs, "rils_native"));
        }
    }
}

#[test]
fn opaque_marker_is_rejected_on_non_struct_exports() {
    let module: ItemMod = syn::parse_quote! {
        mod native {
            #[rils_enum]
            #[rils_native(opaque, crate::Choice)]
            pub enum Choice { Empty }
        }
    };
    assert!(
        expand(syn::parse_quote!(core::fixture), module)
            .unwrap_err()
            .to_string()
            .contains("only on a #[rils_struct]")
    );
}

#[test]
fn marked_trait_impl_cannot_target_a_rust_helper() {
    let module: ItemMod = syn::parse_quote! {
        mod native {
            #[rils_struct]
            pub struct Exported;
            pub struct Helper;
            #[rils_impl]
            impl Clone for Helper {
                fn clone(&self) -> Self { Self }
            }
        }
    };
    let error = expand(syn::parse_quote!(core::fixture), module).unwrap_err();
    assert!(error.to_string().contains("exported type"));
}

#[test]
fn generic_source_implementation_emits_rust_checks_without_a_conflicting_impl() {
    let module: ItemMod = syn::parse_str(include_str!("../fixtures/source_impl.rs")).unwrap();
    let output = expand_with_layouts(syn::parse_quote!(core::fixture), module, false).unwrap();
    let output: syn::File = syn::parse2(output).unwrap();
    let Item::Mod(module) = &output.items[0] else {
        unreachable!()
    };
    let items = &module.content.as_ref().unwrap().1;
    assert_eq!(items.len(), 1);
    assert!(matches!(items[0], Item::Const(_)));
}

#[test]
fn mixed_trait_derive_requires_an_explicit_target() {
    let module: ItemMod = syn::parse_quote! {
        mod native {
            #[rils_trait]
            pub trait Marker: super::Marker {}

            #[rils_derive]
            fn derive_marker() {}
        }
    };
    assert!(expand(syn::parse_quote!(core::fixture), module).is_err());
}

#[test]
fn single_declarations_require_export_markers_too() {
    for module in [
        syn::parse_quote! {
            mod native { pub struct Buffer; }
        },
        syn::parse_quote! {
            mod native { pub enum State { Ready } }
        },
        syn::parse_quote! {
            mod native { pub trait Marker: super::Marker {} }
        },
    ] {
        let error = expand(syn::parse_quote!(core::fixture), module).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("expected a marked Rils declaration")
        );
    }
}

#[test]
fn derive_target_must_be_a_marked_trait_even_in_a_single_declaration_module() {
    let module: ItemMod = syn::parse_quote! {
        mod native {
            #[rils_trait]
            pub trait Clone: ::core::clone::Clone {
                fn clone(&self) -> Self;
            }

            #[rils_derive(Copy)]
            fn derive_copy() {}
        }
    };
    let error = expand(syn::parse_quote!(core::clone), module).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("derive target must be an exported trait")
    );
}

#[test]
fn helper_type_cannot_claim_a_rils_trait_implementation() {
    let module: ItemMod = syn::parse_quote! {
        mod native {
            #[rils_struct]
            pub struct Exported;

            #[rils_impl(Clone)]
            pub struct Helper;
        }
    };
    let error = expand(syn::parse_quote!(core::fixture), module).unwrap_err();
    assert!(error.to_string().contains("must be marked #[rils_struct]"));
}

#[test]
fn unrelated_trait_impl_methods_are_not_flattened_into_inherent_exports() {
    let module: ItemMod = syn::parse_quote! {
        mod native {
            #[rils_struct]
            pub struct Exported;

            impl Clone for Exported {
                #[export_rils]
                fn clone(&self) -> Self { Self }
            }
        }
    };
    let error = expand(syn::parse_quote!(core::fixture), module).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("only allowed on inherent impl methods")
    );
}
