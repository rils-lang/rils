use super::*;

#[test]
fn arbitrary_context_methods_generate_symbols_arity_and_bridge_metadata() {
    let file = syn::parse_file(include_str!("../fixtures/context_call.rs")).unwrap();
    let syn::Item::Mod(module) = file.items.into_iter().next().unwrap() else {
        panic!()
    };
    let definition = Definition::parse(syn::parse_quote!(core::fixture::probe), module).unwrap();
    let tokens = tokens(&definition).unwrap().unwrap();
    syn::parse2::<syn::File>(tokens.clone()).unwrap();
    let text = tokens.to_string();
    for expected in [
        "core::fixture::probe::inspect",
        "core::fixture::probe::change",
        "fixture :: handlers :: inspect",
        "fixture :: handlers :: change",
        "arguments . len () == 2",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    let metadata = super::super::metadata::metadata_tokens(&definition)
        .unwrap()
        .to_string();
    assert_eq!(metadata.matches("native_bridge : true").count(), 2);
}

#[test]
fn duplicate_context_handlers_are_rejected() {
    let method = syn::parse_quote! {
        #[rils_context(fixture::one)]
        #[rils_context(fixture::two)]
        pub fn change(&mut self) { todo!() }
    };
    let Err(error) = handler(&method) else {
        panic!("duplicate handler must be rejected");
    };
    assert!(error.to_string().contains("only one"));
}
