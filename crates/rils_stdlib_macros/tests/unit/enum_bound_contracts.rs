use crate::decl_rils::Definition;

#[test]
fn carrier_traits_cannot_satisfy_language_generic_bounds() {
    for source in [
        include_str!("../fixtures/enum_bounds/clone_method.rs"),
        include_str!("../fixtures/enum_bounds/equality_impl.rs"),
        include_str!("../fixtures/enum_bounds/display_method.rs"),
    ] {
        let module = syn::parse_str(source).unwrap();
        let error = Definition::parse(syn::parse_quote!(core::fixture::holder), &module)
            .err()
            .unwrap();
        assert!(
            error.to_string().contains("dynamic trait bridge"),
            "{error}"
        );
    }
}

#[test]
fn formatting_only_error_bounds_preserve_declared_failure_bodies() {
    let module = syn::parse_str(include_str!("../fixtures/enum_bounds/error_display.rs")).unwrap();
    let definition = Definition::parse(syn::parse_quote!(core::fixture::holder), &module).unwrap();
    assert_eq!(definition.methods.len(), 1);
}
