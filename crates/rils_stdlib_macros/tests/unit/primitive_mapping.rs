use super::*;

#[test]
fn primitive_mapping_rejects_ambiguous_or_incompatible_storage() {
    for item in [
        quote!(
            #[rils_struct]
            #[rils_primitive(bool, sample::Flag)]
            pub struct Flag(char);
        ),
        quote!(
            #[rils_struct]
            #[rils_primitive(bool, sample::Flag)]
            pub struct Flag(pub bool);
        ),
        quote!(
            #[rils_struct]
            #[rils_primitive(string, sample::Flag)]
            pub struct Flag(String);
        ),
        quote!(
            #[rils_struct]
            #[rils_primitive(bool, sample::Flag)]
            pub struct Flag<T>(T);
        ),
        quote!(
            #[rils_primitive(bool, sample::Flag)]
            pub struct Flag(bool);
        ),
        quote!(
            #[rils_struct]
            #[rils_primitive(bool, sample::Flag)]
            #[rils_primitive(bool, sample::Flag)]
            pub struct Flag(bool);
        ),
        quote!(
            #[rils_struct]
            #[rils_primitive(bool, sample::Flag)]
            #[rils_native(opaque, sample::Flag)]
            pub struct Flag(bool);
        ),
    ] {
        assert!(mapping(&syn::parse2::<ItemStruct>(item).unwrap()).is_err());
    }
}

#[test]
fn primitive_bridges_reject_signatures_without_owned_conversion() {
    for method in [
        quote!(
            fn make(&self) -> Self {
                Self(self.0)
            }
        ),
        quote!(
            fn make<T>() -> Self {
                Self(false)
            }
        ),
        quote!(
            fn make(value: &Self) -> Self {
                Self(value.0)
            }
        ),
        quote!(
            unsafe fn make() -> Self {
                Self(false)
            }
        ),
        quote!(
            fn make() -> bool {
                false
            }
        ),
        quote!(
            #[rils_return(bool)]
            fn make() -> Self {
                Self(false)
            }
        ),
    ] {
        let module: ItemMod = syn::parse2(quote! {
            mod test {
                #[rils_struct] #[rils_primitive(bool, sample::Flag)] pub struct Flag(bool);
                #[rils_impl] impl Factory for Flag { #method }
            }
        })
        .unwrap();
        assert!(Definition::parse(syn::parse_quote!(core::primitive::flag), module).is_err());
    }
}

#[test]
fn primitive_declaration_mode_keeps_source_impls_separate_from_user_extensions() {
    for target in ["bool", "char", "()"] {
        let source = format!("impl Default for {target} {{ fn default() -> Self {{}} }}");
        assert!(
            rils_syntax::parser::parse_builtin_declarations(rils_syntax::lex(&source).unwrap())
                .is_ok()
        );
        assert!(rils_syntax::parser::parse(rils_syntax::lex(&source).unwrap()).is_err());
    }
}
