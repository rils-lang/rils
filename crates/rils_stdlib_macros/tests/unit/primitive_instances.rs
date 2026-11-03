use super::*;

const SOURCE: &str = include_str!("../fixtures/primitive_instances.rs");

#[test]
fn instance_selection_rejects_empty_duplicate_unknown_and_misplaced_selections() {
    for (replacement, diagnostic) in [
        ("#[rils_instances()]", "cannot be empty"),
        ("#[rils_instances(i16, i16)]", "duplicate selected instance"),
        ("#[rils_instances(i32)]", "not a member"),
        ("#[rils_instances(f32)]", "not a member"),
        (
            "#[rils_instances(i16)] #[rils_instances(u32)]",
            "duplicate instance selection",
        ),
    ] {
        let module =
            syn::parse_str(&SOURCE.replace("#[rils_instances(i16)]", replacement)).unwrap();
        let error = Definition::parse(syn::parse_quote!(core::integer), module)
            .err()
            .unwrap();
        assert!(error.to_string().contains(diagnostic), "{error}");
    }
    let module = syn::parse_str(&SOURCE.replace("#[rils_impl]", "")).unwrap();
    assert!(
        Definition::parse(syn::parse_quote!(core::integer), module)
            .err()
            .unwrap()
            .to_string()
            .contains("exported family trait impl")
    );
}

#[test]
fn overlapping_implementation_ranges_are_rejected_before_emitting_code() {
    for selection in [
        quote::quote!(),
        quote::quote!(#[rils_instances(i16)]),
        quote::quote!(#[rils_instances(i16, u32)]),
    ] {
        let mut module: syn::ItemMod = syn::parse_str(SOURCE).unwrap();
        module.content.as_mut().unwrap().1.push(syn::parse_quote! {
            #[rils_impl] #selection
            impl<TNum> ::core::ops::Neg for Number<TNum> {
                type Output = Self;
                fn neg(self) -> Self { self }
            }
        });
        let error = Definition::parse(syn::parse_quote!(core::integer), module)
            .err()
            .unwrap();
        assert!(error.to_string().contains("overlapping"), "{error}");
    }
}
