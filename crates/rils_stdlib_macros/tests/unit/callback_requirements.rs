use super::Requirements;

#[test]
fn native_callback_requirements_preserve_all_three_kinds_and_parameter_positions() {
    let signature: syn::Signature = syn::parse_quote! {
        fn callbacks<T, E, F, G, H>(self, value: T, first: F, second: G, third: H)
        where
            F: Fn(T) -> std::result::Result<T, E>,
            G: std::ops::FnMut(T) -> std::result::Result<T, E>,
            H: core::ops::FnOnce(T) -> std::result::Result<T, E>
    };
    let requirements = Requirements::from_signature(&signature);
    let tokens = requirements.tokens().to_string();
    for (index, kind) in [(1, "Shared"), (2, "Mut"), (3, "Once")] {
        assert!(
            tokens.contains(&format!(
                "({index}usize , crate :: CallableTraitKind :: {kind})"
            )),
            "{tokens}"
        );
    }
    let docs = requirements.documentation("Callbacks.".into());
    assert!(docs.contains("`first` requires `core::ops::Fn`"));
    assert!(docs.contains("`second` requires `core::ops::FnMut`"));
    assert!(docs.contains("`third` requires `core::ops::FnOnce`"));
}
