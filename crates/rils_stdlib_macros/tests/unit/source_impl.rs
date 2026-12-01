use super::*;

fn fixture() -> ItemImpl {
    let module: syn::ItemMod = syn::parse_str(include_str!("../fixtures/source_impl.rs")).unwrap();
    let syn::Item::Impl(item) = module.content.unwrap().1.remove(0) else {
        unreachable!()
    };
    item
}

#[test]
fn source_impl_preserves_bounds_associated_types_and_actual_method_body() {
    let definition = Definition::parse(&syn::parse_quote!(core::fixture), &fixture()).unwrap();
    assert_eq!(definition.module, "core::fixture");
    let source = definition.source.replace(' ', "");
    assert_eq!(
        source,
        "impl<I:Iterator>IntoIteratorforI{typeItem=<IasIterator>::Item;typeIntoIter=I;fninto_iter(self)->I{self}}"
    );
    assert_eq!(
        definition.id,
        "core::fixture::impl<I:Iterator>IntoIteratorforI{}"
    );
    let check = definition.rust_check().unwrap();
    syn::parse2::<syn::ItemConst>(check.clone()).unwrap();
    let check = check.to_string().replace(' ', "");
    assert!(
        check
            .contains("fn__rils_body_into_iter<I:Iterator>(__rils_receiver:I)->I{__rils_receiver}")
    );
    assert!(check.contains("IntoIterator<Item=<IasIterator>::Item,IntoIter=I>"));
    assert!(check.contains("let_:fn(I)->I=<IasIntoIterator>::into_iter;"));
    assert!(!check.contains("impl<I"));
}

#[test]
fn declaration_identity_depends_on_header_instead_of_body_or_position() {
    let original = fixture();
    let mut changed = original.clone();
    let ImplItem::Fn(method) = &mut changed.items[2] else {
        unreachable!()
    };
    method.block = syn::parse_quote!({
        let value = self;
        value
    });
    let original = Definition::parse(&syn::parse_quote!(core::fixture), &original).unwrap();
    let changed = Definition::parse(&syn::parse_quote!(core::fixture), &changed).unwrap();
    assert_eq!(original.id, changed.id);
    assert_ne!(original.source, changed.source);
}

#[test]
fn nominal_impls_remain_native_and_only_bare_parameters_select_source() {
    let nominal: ItemImpl = syn::parse_quote! {
        #[rils_impl]
        impl<T: Clone> Clone for Container<T> {
            fn clone(&self) -> Self { self.clone() }
        }
    };
    assert!(!is_source(&nominal).unwrap());
    assert!(is_source(&fixture()).unwrap());
    let mut duplicate = fixture();
    duplicate.attrs.push(syn::parse_quote!(#[rils_impl]));
    assert!(is_source(&duplicate).is_err());
    let mut arguments = fixture();
    arguments.attrs = vec![syn::parse_quote!(#[rils_impl(source)])];
    assert!(is_source(&arguments).is_err());
}

#[test]
fn unsupported_templates_fail_at_the_declaration() {
    let mut cases = Vec::new();
    let mut item = fixture();
    item.generics = syn::parse_quote!(<I>);
    cases.push(item);
    let mut item = fixture();
    item.generics = syn::parse_quote!(<I: Iterator, T>);
    cases.push(item);
    let mut item = fixture();
    item.generics = syn::parse_quote!(<I: ?Sized>);
    cases.push(item);
    let mut item = fixture();
    item.unsafety = Some(Default::default());
    cases.push(item);
    let mut item = fixture();
    item.items[2] = syn::parse_quote! {
        #[rils_context(crate::bridge)]
        fn into_iter(self) -> I { self }
    };
    cases.push(item);
    let mut item = fixture();
    item.items[2] = syn::parse_quote! {
        fn into_iter<T>(self) -> I { self }
    };
    cases.push(item);
    for item in cases {
        assert!(Definition::parse(&syn::parse_quote!(core::fixture), &item).is_err());
    }
}

#[test]
fn borrowed_and_static_receivers_are_rejected_until_original_place_binding_exists() {
    for method in [
        syn::parse_quote!(
            fn inspect(&self) -> &Self {
                self
            }
        ),
        syn::parse_quote!(
            fn inspect(&mut self) -> &mut Self {
                self
            }
        ),
        syn::parse_quote!(
            fn create(value: I) -> I {
                value
            }
        ),
    ] {
        let mut item = fixture();
        item.items[2] = ImplItem::Fn(method);
        let error = Definition::parse(&syn::parse_quote!(core::fixture), &item)
            .err()
            .unwrap();
        assert!(
            error.to_string().contains("owned self or mut self"),
            "{error}"
        );
    }
    let mut item = fixture();
    item.items[2] = syn::parse_quote!(
        fn into_iter(mut self) -> I {
            self
        }
    );
    assert!(Definition::parse(&syn::parse_quote!(core::fixture), &item).is_ok());
}

#[test]
fn source_body_scope_accepts_only_lexical_bindings_and_explicit_external_paths() {
    let parameter = syn::parse_quote!(I);
    for method in [
        syn::parse_quote!(
            fn sample(self, input: I) -> I {
                let value: I = input;
                value
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> i32 {
                self.measure() + 1
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                let count: i32 = 1;
                let output = {
                    let value = self;
                    value
                };
                if count > 0 { output } else { loop {} }
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                let output: core::option::Option<I> = core::option::Option::Some(self);
                match output {
                    core::option::Option::Some(value) => value,
                    core::option::Option::None => loop {},
                }
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> i32 {
                let mut sum = 0;
                for value in self {
                    sum = sum + value;
                }
                sum
            }
        ),
    ] {
        body_scope::validate(&method, &parameter).unwrap();
    }
    for method in [
        syn::parse_quote!(
            fn sample(self) -> I {
                helper(self)
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                self::helper(self)
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                super::helper(self)
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                crate::helper(self)
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                let value: Local = self;
                value
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                let value: core::option::Option<Local> = self;
                value
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                let value = helper;
                let helper = self;
                value
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                {
                    let value = self;
                }
                value
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                for value in self {}
                value
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                match self {
                    value => value,
                }
                value
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                let closure = || self;
                closure()
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                assert!(true);
                self
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                use core::option::Option;
                self
            }
        ),
        syn::parse_quote!(
            fn sample(self) -> I {
                match self {
                    None => loop {},
                }
            }
        ),
    ] {
        assert!(
            body_scope::validate(&method, &parameter).is_err(),
            "{}",
            method.to_token_stream()
        );
    }
}
