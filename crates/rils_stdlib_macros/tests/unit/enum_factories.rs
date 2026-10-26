use super::*;

#[test]
fn enum_factory_signatures_reject_unsupported_or_bound_dependent_calls() {
    for method in [
        syn::parse_quote!(
            fn create(value: T) -> Self {
                Self::Some(value)
            }
        ),
        syn::parse_quote!(
            fn create<U>() -> Self {
                Self::None
            }
        ),
        syn::parse_quote!(
            fn create() -> bool {
                true
            }
        ),
        syn::parse_quote!(
            unsafe fn create() -> Self {
                Self::None
            }
        ),
    ] {
        let mut implementation: ItemImpl = syn::parse_quote!(
            impl<T> Factory for Option<T> {}
        );
        implementation.items.push(syn::ImplItem::Fn(method));
        let declaration = trait_impls::ConditionalImpl {
            trait_name: "Factory".into(),
            requirements: vec![],
        };
        assert!(sum::factory::Factory::parse(&implementation, &declaration).is_err());
    }
    let implementation = syn::parse_quote!(
        impl<T: Clone> Factory for Option<T> {
            fn create() -> Self {
                Self::None
            }
        }
    );
    let declaration = trait_impls::ConditionalImpl {
        trait_name: "Factory".into(),
        requirements: vec![("T".into(), "Clone".into())],
    };
    assert!(sum::factory::Factory::parse(&implementation, &declaration).is_err());
}

#[test]
fn receiver_trait_methods_remain_capabilities_until_their_language_bridge_exists() {
    let implementation = syn::parse_quote!(
        impl<T: Clone> Clone for Option<T> {
            fn clone(&self) -> Self {
                loop {}
            }
        }
    );
    let declaration = trait_impls::ConditionalImpl {
        trait_name: "Clone".into(),
        requirements: vec![("T".into(), "Clone".into())],
    };
    assert!(
        sum::factory::Factory::parse(&implementation, &declaration)
            .unwrap()
            .is_none()
    );
}
