//! Explicit fixed Rust storage for a family of language type instantiations.

use super::*;
use syn::{GenericParam, Ident, Token, parse::Parse, parse::ParseStream};

struct Specification {
    kind: Ident,
    wrapper: Path,
}

impl Parse for Specification {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let kind = input.parse()?;
        input.parse::<Token![,]>()?;
        let wrapper = input.parse()?;
        Ok(Self { kind, wrapper })
    }
}

pub(in crate::decl_rils) fn parameter(item: &ItemStruct) -> syn::Result<Option<Path>> {
    let mut markers = item
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("rils_native"));
    let Some(marker) = markers.next() else {
        return Ok(None);
    };
    if markers.next().is_some() {
        return Err(Error::new_spanned(
            marker,
            "duplicate #[rils_native] mapping",
        ));
    }
    if !item
        .attrs
        .iter()
        .any(|attribute| attribute.path().is_ident("rils_struct"))
    {
        return Err(Error::new_spanned(
            marker,
            "#[rils_native] requires #[rils_struct]",
        ));
    }
    let specification: Specification = marker.parse_args()?;
    if specification.kind == "instantiated" {
        super::instances::specification(item)?;
        return Ok(None);
    }
    if specification.kind != "opaque" {
        return Err(Error::new_spanned(marker, "expected opaque native mapping"));
    }
    if specification
        .wrapper
        .segments
        .iter()
        .any(|segment| !matches!(segment.arguments, PathArguments::None))
    {
        return Err(Error::new_spanned(
            &specification.wrapper,
            "opaque wrapper path must omit generic arguments",
        ));
    }
    if storage::parameter(item)?.is_some() {
        return Err(Error::new_spanned(
            marker,
            "opaque native mapping cannot be combined with storage parameters",
        ));
    }
    if item
        .generics
        .params
        .iter()
        .any(|parameter| !matches!(parameter, GenericParam::Type(_)))
    {
        return Err(Error::new_spanned(
            &item.generics,
            "opaque native mapping supports only language type parameters",
        ));
    }
    validate_generics(&item.generics)?;
    if !public_fields(item).is_empty()
        || item
            .fields
            .iter()
            .any(|field| matches!(field.vis, syn::Visibility::Public(_)))
    {
        return Err(Error::new_spanned(
            &item.fields,
            "opaque native storage cannot expose public fields",
        ));
    }
    Ok(Some(specification.wrapper))
}

fn validate_generics(generics: &syn::Generics) -> syn::Result<()> {
    if generics.where_clause.is_some()
        || generics
            .type_params()
            .any(|parameter| !parameter.bounds.is_empty())
    {
        return Err(Error::new_spanned(
            generics,
            "opaque native mapping cannot erase constrained type parameters",
        ));
    }
    Ok(())
}

pub(super) fn validate_impl(item: &ItemStruct, implementation: &ItemImpl) -> syn::Result<()> {
    if parameter(item)?.is_none() {
        return Ok(());
    }
    let exported = implementation
        .attrs
        .iter()
        .any(|attribute| attribute.path().is_ident("rils_impl"))
        || implementation.items.iter().any(|member| {
            matches!(member, ImplItem::Fn(method)
            if method.attrs.iter().any(|attribute| attribute.path().is_ident("export_rils")))
        });
    if exported {
        validate_generics(&implementation.generics)?;
    }
    Ok(())
}

pub(super) fn erased_type(item: &ItemStruct, wrapper: &Path) -> proc_macro2::TokenStream {
    let arguments = item
        .generics
        .type_params()
        .map(|_| quote!(rils_value::DynamicValue))
        .collect::<Vec<_>>();
    if arguments.is_empty() {
        quote!(#wrapper)
    } else {
        quote!(#wrapper<#(#arguments),*>)
    }
}

pub(in crate::decl_rils) fn implementation(
    path: Path,
    module: ItemMod,
) -> syn::Result<proc_macro2::TokenStream> {
    let definition = Definition::parse(path, module)?;
    let Some(wrapper) = parameter(&definition.item)?.or(slot::wrapper(&definition.item)?) else {
        return Ok(quote!());
    };
    let ty = mapped_type(&definition.item, &wrapper)?;
    let (name, _) =
        super::super::declaration_identity(&definition.path, &definition.item.ident.to_string());
    let arity = storage::language_parameters(&definition.item)?.len();
    let is_copy = definition.traits.iter().any(|path| path.is_ident("Copy"))
        || definition.trait_impls.iter().any(|implementation| {
            implementation.trait_name == "Copy" && implementation.requirements.is_empty()
        });
    let layout_method = is_copy.then(|| {
        quote! {
            fn make_layout(ty: rils_syntax::Type) -> std::rc::Rc<rils_value::DynamicLayout> {
                rils_value::DynamicLayout::copy_of::<Self>(ty)
            }
        }
    });
    let clone = definition.traits.iter().any(|path| path.is_ident("Clone"))
        || definition.trait_impls.iter().any(|implementation| {
            implementation.trait_name == "Clone" && implementation.requirements.is_empty()
        });
    let clone_method = clone.then(|| quote! {
        fn clone_borrowed(view: rils_value::DynamicValueRef<'_>) -> std::result::Result<rils_value::DynamicValue, std::string::String> {
            rils_value::DynamicValue::from_rust(
                view.layout()?,
                view.with_rust::<Self, _>(std::clone::Clone::clone)?,
            )
        }
    });
    Ok(quote! {
        impl rils_native::OpaqueNative for #ty {
            const NAME: &'static str = #name;
            const PARAMETERS: usize = #arity;
            #layout_method
            #clone_method
        }
    })
}

pub(super) fn layout_tokens(definition: &Definition, wrapper: &Path) -> proc_macro2::TokenStream {
    let ty = mapped_type(&definition.item, wrapper).expect("validated native mapping");
    quote! {
        pub fn matches(ty: &crate::Type) -> bool {
            matches!(ty, crate::Type::Named { name, arguments }
                if name == <#ty as rils_native::OpaqueNative>::NAME
                    && arguments.len() == <#ty as rils_native::OpaqueNative>::PARAMETERS)
        }
        pub fn layout(
            ty: &crate::Type,
            _: &rils_value::LayoutContext,
        ) -> Option<Result<std::rc::Rc<rils_value::DynamicLayout>, String>> {
            matches(ty).then(|| <#ty as rils_native::OpaqueNative>::layout(ty))
        }
        pub fn clone_borrowed(view: rils_value::DynamicValueRef<'_>) -> Result<rils_value::DynamicValue, String> {
            <#ty as rils_native::OpaqueNative>::clone_borrowed(view)
        }
    }
}

fn mapped_type(item: &ItemStruct, wrapper: &Path) -> syn::Result<proc_macro2::TokenStream> {
    Ok(if storage::kind(item)? == Some(storage::Kind::Slot) {
        slot::erased_type(wrapper)
    } else {
        erased_type(item, wrapper)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_mapping_requires_an_explicit_valid_unconstrained_storage_declaration() {
        for source in [
            "#[rils_native(opaque, crate::Handle)] pub struct Handle<T>(T);",
            "#[rils_struct] #[rils_native] pub struct Handle<T>(T);",
            "#[rils_struct] #[rils_native(opaque)] pub struct Handle<T>(T);",
            "#[rils_struct] #[rils_native(sequence, crate::Handle)] pub struct Handle<T>(T);",
            "#[rils_struct] #[rils_native(opaque, crate::Handle<T>)] pub struct Handle<T>(T);",
            "#[rils_struct] #[rils_native(opaque, crate::Handle, extra)] pub struct Handle<T>(T);",
            "#[rils_struct] #[rils_native(opaque, crate::Handle)] #[rils_native(opaque, crate::Handle)] pub struct Handle<T>(T);",
            "#[rils_struct] #[rils_native(opaque, crate::Handle)] pub struct Handle<T: Clone>(T);",
            "#[rils_struct] #[rils_native(opaque, crate::Handle)] pub struct Handle<T>(T) where T: Clone;",
            "#[rils_struct] #[rils_native(opaque, crate::Handle)] pub struct Handle<'a>(&'a i32);",
            "#[rils_struct] #[rils_native(opaque, crate::Handle)] pub struct Handle<const N: usize>([i32; N]);",
            "#[rils_struct] #[rils_native(opaque, crate::Handle)] pub struct Handle<T> { pub value: T }",
            "#[rils_struct] #[rils_native(opaque, crate::Handle)] pub struct Handle<T>(pub T);",
            "#[rils_struct] #[rils_native(opaque, crate::Handle)] pub struct Handle<T, #[rils_storage(sequence, crate::Handle, backend = rils_stdlib::storage::Contiguous)] S = Vec<T>>(S);",
        ] {
            let item = syn::parse_str::<ItemStruct>(source).unwrap();
            assert!(
                parameter(&item).is_err(),
                "unexpected valid mapping: {source}"
            );
        }
        let item: ItemStruct = syn::parse_quote! {
            #[rils_struct]
            #[rils_native(opaque, crate::Handle)]
            pub struct Handle<A, B>(std::rc::Rc<(A, B)>);
        };
        assert_eq!(
            parameter(&item)
                .unwrap()
                .unwrap()
                .to_token_stream()
                .to_string(),
            "crate :: Handle"
        );
        let item: ItemStruct = syn::parse_quote!(
            pub struct Box<T>(std::boxed::Box<T>);
        );
        assert!(parameter(&item).unwrap().is_none());
        assert!(!super::super::supports_layout(&item));
    }

    #[test]
    fn exported_bounds_fail_before_erased_wrapper_instantiation() {
        let item: ItemStruct = syn::parse_quote! {
            #[rils_struct]
            #[rils_native(opaque, crate::Handle)]
            pub struct Handle<T>(std::boxed::Box<T>);
        };
        for implementation in [
            syn::parse_quote! {
                #[rils_impl]
                impl<T: Clone> Clone for Handle<T> {
                    fn clone(&self) -> Self { Self(self.0.clone()) }
                }
            },
            syn::parse_quote! {
                impl<T> Handle<T> where T: Clone {
                    #[export_rils]
                    pub fn duplicate(&self) -> Self { Self(self.0.clone()) }
                }
            },
        ] {
            let error = validate_impl(&item, &implementation).unwrap_err();
            assert!(error.to_string().contains("constrained type parameters"));
        }
        let helper: ItemImpl = syn::parse_quote! {
            impl<T: Clone> Handle<T> {
                fn duplicate(&self) -> Self { Self(self.0.clone()) }
            }
        };
        validate_impl(&item, &helper).unwrap();
    }

    fn definition_with_method(method: ImplItemFn) -> Definition {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                #[rils_struct]
                #[rils_native(opaque, crate::Handle)]
                pub struct Handle<T>(std::boxed::Box<T>);

                impl<T> Handle<T> { #method }
            }
        };
        Definition::parse(syn::parse_quote!(core::fixture::handle), module).unwrap()
    }

    #[test]
    fn opaque_call_generation_uses_arbitrary_owner_and_method_names() {
        let fixture =
            syn::parse_file(include_str!("../../../tests/fixtures/opaque_storage.rs")).unwrap();
        let module = fixture
            .items
            .into_iter()
            .find_map(|item| match item {
                Item::Mod(module) => Some(module),
                _ => None,
            })
            .unwrap();
        for (owner, arity, methods, constructor) in [
            ("Envelope", 1, &["wrap", "extract"][..], "wrap"),
            ("SharedPair", 2, &["pair", "owners"][..], "pair"),
        ] {
            let mut selected = module.clone();
            selected
                .content
                .as_mut()
                .unwrap()
                .1
                .retain(|item| match item {
                    Item::Struct(item) => item.ident == owner,
                    Item::Impl(item) => {
                        matches!(item.self_ty.as_ref(), Type::Path(ty) if ty.path.is_ident(owner)
                    || ty.path.segments.last().is_some_and(|segment| segment.ident == owner))
                    }
                    _ => false,
                });
            let definition =
                Definition::parse(syn::parse_quote!(core::fixture::handle), selected).unwrap();
            let generated = super::super::opaque_call::tokens(&definition)
                .unwrap()
                .unwrap();
            let syntax = syn::parse2::<syn::File>(generated.clone()).unwrap();
            let linker = syntax
                .items
                .iter()
                .find_map(|item| match item {
                    Item::Fn(f) if f.sig.ident == "link_constructor_symbol" => Some(f),
                    _ => None,
                })
                .unwrap();
            let generated = generated.to_string().replace(' ', "");
            let rust = format!(
                "opaque_fixture::{owner}<{}>",
                vec!["rils_value::DynamicValue"; arity].join(",")
            );
            for method in methods {
                assert!(
                    generated.contains(&format!("<{rust}>::{method}")),
                    "{owner}::{method}"
                );
            }
            assert!(
                quote!(#linker)
                    .to_string()
                    .contains(&format!("\"core::fixture::handle::{constructor}\" => Some"))
            );
        }
    }

    #[test]
    fn opaque_calls_reject_unrepresented_signature_shapes() {
        for (method, expected) in [
            (
                syn::parse_quote! { #[export_rils] pub fn change(&mut self) { todo!() } },
                "owned and shared receivers",
            ),
            (
                syn::parse_quote! { #[export_rils] pub fn inspect(&self, other: T) -> usize { todo!() } },
                "no additional arguments",
            ),
            (
                syn::parse_quote! { #[export_rils] pub fn convert<U>(self, other: U) -> Self { todo!() } },
                "method type parameters",
            ),
            (
                syn::parse_quote! { #[export_rils] pub fn borrowed(value: &T) -> Self { todo!() } },
                "opaque input",
            ),
            (
                syn::parse_quote! { #[export_rils] pub fn aggregate(value: Vec<T>) -> Self { todo!() } },
                "opaque input",
            ),
            (
                syn::parse_quote! { #[export_rils] pub fn inspect(&self) -> &T { todo!() } },
                "opaque result",
            ),
        ] {
            let definition = definition_with_method(method);
            let error = super::super::opaque_call::tokens(&definition).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    #[test]
    fn opaque_nested_optional_wrapper_result_preserves_its_declared_shape() {
        let definition = definition_with_method(syn::parse_quote! {
            #[export_rils]
            pub fn observe(&self) -> Option<Other<T>> { todo!() }
        });
        let generated = super::super::opaque_call::tokens(&definition)
            .unwrap()
            .unwrap();
        syn::parse2::<syn::File>(generated.clone()).unwrap();
        let generated = generated.to_string().replace(' ', "");
        assert!(generated.contains("call.opaque(value,inner_type)"));
        assert!(generated.contains("call.option(expected,child)"));
        assert!(generated.contains("<crate::Handle<rils_value::DynamicValue>>::observe"));
    }
}
