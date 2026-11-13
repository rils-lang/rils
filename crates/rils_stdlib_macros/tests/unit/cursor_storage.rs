use super::*;

#[test]
fn cursor_bridge_uses_the_declared_wrapper_and_trait_for_single_and_tuple_items() {
    let module = fixture_module();
    for declaration in super::super::super::export_module::native_declarations(
        &syn::parse_quote!(core::fixture),
        &module,
    )
    .unwrap()
    {
        let super::super::super::export_module::NativeDeclaration::Type { path, module } =
            declaration
        else {
            continue;
        };
        let definition = Definition::parse(path, module).unwrap();
        let generated = tokens(&definition).unwrap().unwrap();
        syn::parse2::<syn::File>(generated.clone()).unwrap();
        let generated = generated.to_string();
        assert!(generated.contains("cursor_descriptor"));
        assert!(generated.contains("cursor_item_type"));
        assert!(generated.contains("receiver_mut :: < crate :: value :: NativeCursor"));
        assert!(
            generated.contains("as std :: iter :: Iterator > :: next"),
            "{generated}"
        );
        assert!(generated.contains("Iterator::next"));
        assert!(generated.contains("transpose"));
        assert!(!generated.contains("indexed_iter"));
        let metadata = metadata_tokens(&definition).unwrap().to_string();
        assert!(metadata.contains("native_bridge : true"));
        assert!(!definition.source().unwrap().contains("S::Item"));
    }
}

#[test]
fn cursor_catalog_substitutes_declared_items_and_does_not_guess_type_names() {
    let catalog = fixture_catalog();
    for (input, expected) in [
        (syn::parse_quote!(Traversal<&K>), quote!(&K)),
        (syn::parse_quote!(Entries<&K, &V>), quote!((&V, &K))),
    ] {
        assert_eq!(
            catalog
                .item_type(&input)
                .unwrap()
                .to_token_stream()
                .to_string(),
            expected.to_string()
        );
    }
    for unknown in [
        syn::parse_quote!(Option<&K>),
        syn::parse_quote!(Iter<&K>),
        syn::parse_quote!(Traversal<K, V>),
        syn::parse_quote!(Entries<K>),
    ] {
        assert!(catalog.item_type(&unknown).is_none());
    }
}

#[test]
fn standalone_cursor_context_retains_the_original_namespace() {
    let module = fixture_module();
    for declaration in super::super::super::export_module::native_declarations(
        &syn::parse_quote!(std::fixture),
        &module,
    )
    .unwrap()
    {
        let super::super::super::export_module::NativeDeclaration::Type { path, module } =
            declaration
        else {
            continue;
        };
        let catalog = Catalog::from_definition(&path, &module).unwrap();
        assert!(
            catalog
                .item_type(&syn::parse_quote!(std::fixture::Traversal<T>))
                .is_some()
        );
        assert_eq!(
            catalog
                .item_type(&syn::parse_quote!(std::fixture::Entries<K, V>))
                .unwrap()
                .to_token_stream()
                .to_string(),
            quote!((V, K)).to_string(),
        );
        assert!(
            catalog
                .item_type(&syn::parse_quote!(Traversal<T>))
                .is_none()
        );
    }
}

#[test]
fn cursor_contract_rejects_undeclared_items_and_unsupported_receiver_shapes() {
    for declaration in [
        syn::parse_quote!(
            struct Bad<T, #[rils_storage(cursor, crate::Bad)] S = Vec<T>>(S);
        ),
        syn::parse_quote!(
            struct Bad<T, #[rils_storage(cursor(Other), crate::Bad)] S = Vec<T>>(S);
        ),
        syn::parse_quote!(
            struct Bad<T, #[rils_storage(cursor(T), crate::Bad, backend = crate::Backend)] S = Vec<T>>(
                S,
            );
        ),
        syn::parse_quote!(
            struct Bad<T, #[rils_storage(cursor(T), crate::Bad)] S = Vec<T>> {
                pub value: S,
            }
        ),
    ] {
        assert!(storage::kind(&declaration).is_err());
    }
    let implementation = syn::parse_quote! {
        impl<T> std::iter::Iterator for Cursor<T> {
            type Item = T;
            fn next(&mut self) -> Option<Self::Item> { todo!() }
        }
    };
    for signature in [
        syn::parse_quote!(fn next(&self) -> Option<T>),
        syn::parse_quote!(fn next(&mut self, amount: usize) -> Option<T>),
        syn::parse_quote!(fn next(&mut self) -> Result<T, String>),
        syn::parse_quote!(fn next(&mut self) -> Option<(T, T)>),
    ] {
        let mut method: ImplItemFn = syn::parse_quote!(
            fn next(&mut self) -> Option<T> {
                todo!()
            }
        );
        method.sig = signature;
        assert!(validate_method(&method, &implementation, &syn::parse_quote!(T)).is_err());
    }
}
