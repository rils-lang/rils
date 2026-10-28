use super::*;

#[test]
fn context_markers_reject_unsupported_owners_and_unexported_methods() {
    for declaration in [
        syn::parse_quote! {
            mod native {
                #[rils_enum]
                pub enum Probe { Empty }
                impl Probe {
                    #[export_rils]
                    #[rils_context(fixture::inspect)]
                    pub fn inspect(&self) -> bool { true }
                }
            }
        },
        syn::parse_quote! {
            mod native {
                #[rils_struct]
                pub struct Probe;
                impl Probe {
                    #[rils_context(fixture::inspect)]
                    pub fn inspect(&self) -> bool { true }
                }
            }
        },
    ] {
        let error =
            expand_with_layouts(syn::parse_quote!(core::fixture), declaration, false).unwrap_err();
        assert!(
            error.to_string().contains("#[rils_context] requires"),
            "{error}"
        );
    }
}
