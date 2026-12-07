use super::*;

fn fixture() -> ItemMod {
    syn::parse_str(include_str!("../fixtures/slot_storage.rs")).unwrap()
}

#[test]
fn slot_bridge_calls_arbitrary_declared_methods_and_hides_the_backend() {
    let definition =
        Definition::parse(syn::parse_quote!(core::fixture::capsule), fixture()).unwrap();
    let source = definition.source().unwrap().replace(' ', "");
    assert!(source.contains("structCapsule<E>"), "{source}");
    assert!(!source.contains("State"), "{source}");
    let metadata = super::super::metadata_tokens(&definition)
        .unwrap()
        .to_string();
    assert!(
        metadata.contains("type_parameters : & [\"E\"]"),
        "{metadata}"
    );
    let bridge = tokens(&definition).unwrap().unwrap();
    syn::parse2::<syn::File>(bridge.clone()).unwrap();
    let bridge = bridge.to_string();
    for method in &definition.methods {
        assert!(bridge.contains(&method.sig.ident.to_string()), "{bridge}");
    }
    assert!(
        bridge.contains("DynamicValue , rils_value :: DynamicSlot"),
        "{bridge}"
    );
    assert!(
        bridge.contains("finish_projection (result , false)"),
        "{bridge}"
    );
    assert!(
        bridge.contains("finish_projection (result , true)"),
        "{bridge}"
    );
    assert!(bridge.contains("commit_receiver_context"), "{bridge}");
    assert!(bridge.contains("fresh_result_context"), "{bridge}");
    assert!(!bridge.contains("native_storage"));
    assert!(
        super::super::vector::tokens(&definition, &super::super::cursor::Catalog::default())
            .is_none()
    );
}

#[test]
fn slot_layout_is_indirect_and_never_resolves_the_element_layout() {
    let definition =
        Definition::parse(syn::parse_quote!(core::fixture::capsule), fixture()).unwrap();
    assert!(super::super::supports_layout(&definition.item));
    assert!(super::super::has_opaque_mapping(&definition.item).unwrap());
    let mapping =
        opaque::implementation(syn::parse_quote!(core::fixture::capsule), fixture()).unwrap();
    syn::parse2::<syn::File>(mapping.clone()).unwrap();
    let mapping = mapping.to_string();
    assert!(
        mapping.contains("OpaqueNative for crate :: Capsule"),
        "{mapping}"
    );
    assert!(mapping.contains("PARAMETERS : usize = 1usize"), "{mapping}");
    let layout = super::super::layout::tokens(&definition).unwrap();
    syn::parse2::<syn::File>(layout.clone()).unwrap();
    let layout = layout.to_string();
    assert!(layout.contains("OpaqueNative > :: layout (ty)"), "{layout}");
    assert!(!layout.contains("resolve_child"), "{layout}");
}

#[test]
fn slot_marker_rejects_ambiguous_storage_and_exposed_layouts() {
    for source in [
        "struct Capsule<T, #[rils_storage(slot, crate::Capsule)] S = Vec<T>>(S);",
        "struct Capsule<T, #[rils_storage(slot(Other), crate::Capsule)] S = Vec<T>>(S);",
        "struct Capsule<T, #[rils_storage(slot((T, T)), crate::Capsule)] S = Vec<T>>(S);",
        "struct Capsule<T, U, #[rils_storage(slot(T), crate::Capsule)] S = Vec<T>>(S, U);",
        "struct Capsule<T, #[rils_storage(slot(T), crate::Capsule<T>)] S = Vec<T>>(S);",
        "struct Capsule<T, #[rils_storage(slot(T), crate::Capsule)] S>(S);",
        "struct Capsule<#[rils_storage(slot(T), crate::Capsule)] S = Vec<()>, T = ()>(S);",
        "struct Capsule<T, #[rils_storage(slot(T), crate::Capsule)] S = Vec<T>> { pub value: T }",
        "struct Capsule<T, #[rils_storage(slot(T), crate::Capsule)] S = Vec<T>>(pub S);",
    ] {
        let item = syn::parse_str::<ItemStruct>(source).unwrap();
        assert!(storage::parameter(&item).is_err(), "{source}");
    }
}

#[test]
fn slot_bridge_rejects_signatures_outside_its_declared_protocol() {
    for source in [
        "fn into_inner(self) -> E { todo!() }",
        "fn deref_mut(&mut self) -> &mut E { todo!() }",
    ] {
        let method = syn::parse_str::<ImplItemFn>(source).unwrap();
        assert!(
            Signature::parse(&method, &syn::parse_quote!(E)).is_ok(),
            "{source}"
        );
    }
    for source in [
        "fn create() -> Self { todo!() }",
        "fn create(value: E) -> E { todo!() }",
        "fn consume_self(self) -> Self { todo!() }",
        "fn mut_shared(&mut self) -> &E { todo!() }",
        "fn modify(&mut self, value: E) -> E { todo!() }",
        "fn duplicate(&self, value: &E) -> E { todo!() }",
        "fn exchange(&self, left: E, right: E) -> E { todo!() }",
        "fn clone(&self) -> Self { todo!() }",
        "fn inspect(&self) -> &Other { todo!() }",
        "fn borrow_input(&self, value: E) -> &E { todo!() }",
        "fn generic<U>(&self) -> E { todo!() }",
        "fn constrained(&self) -> E where E: Copy { todo!() }",
    ] {
        let method = syn::parse_str::<ImplItemFn>(source).unwrap();
        assert!(
            Signature::parse(&method, &syn::parse_quote!(E)).is_err(),
            "{source}"
        );
    }
}
