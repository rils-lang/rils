//! Collect native registrations declared beside standard-library types.

use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{Item, LitStr, parse::Parser, parse_macro_input};

pub(crate) fn expand(input: TokenStream) -> TokenStream {
    let folder = parse_macro_input!(input as LitStr);
    match collect(&folder) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

fn collect(folder: &LitStr) -> syn::Result<proc_macro2::TokenStream> {
    let mut layouts = Vec::new();
    let mut elements = Vec::new();
    let mut formats = Vec::new();
    let mut equalities = Vec::new();
    let mut hashes = Vec::new();
    let mut comparisons = Vec::new();
    let mut dependencies = Vec::new();
    let mut call_definitions = Vec::new();
    for source in crate::registry_sources::collect(folder)? {
        call_definitions.push(crate::registry_sources::definition_tokens(&source.syntax)?);
        let module = source.module;
        dependencies.push(source.dependency);
        for item in source.syntax.items {
            match item {
                Item::Const(item) if matches!(item.vis, syn::Visibility::Public(_)) => {
                    let name = item.ident.to_string();
                    let ident = &item.ident;
                    if name == "NATIVE_LAYOUT" || name.starts_with("NATIVE_LAYOUT_") {
                        layouts.push(quote!(#module::#ident));
                    } else if name == "NATIVE_ELEMENT" || name.starts_with("NATIVE_ELEMENT_") {
                        elements.push(quote!(#module::#ident));
                    } else if name == "NATIVE_FORMAT" || name.starts_with("NATIVE_FORMAT_") {
                        formats.push(quote!(#module::#ident));
                    } else if name == "NATIVE_EQUALITY" || name.starts_with("NATIVE_EQUALITY_") {
                        equalities.push(quote!(#module::#ident));
                    } else if name == "NATIVE_HASH" || name.starts_with("NATIVE_HASH_") {
                        hashes.push(quote!(#module::#ident));
                    } else if name == "NATIVE_COMPARISON" || name.starts_with("NATIVE_COMPARISON_")
                    {
                        comparisons.push(quote!(#module::#ident));
                    }
                }
                Item::Mod(item)
                    if item
                        .attrs
                        .iter()
                        .any(|attr| attr.path().is_ident("decl_rils")) =>
                {
                    let module_prefix = item
                        .attrs
                        .iter()
                        .find(|attr| attr.path().is_ident("decl_rils"))
                        .map(|attr| attr.parse_args::<syn::Path>())
                        .transpose()?
                        .map(|path| {
                            path.segments
                                .iter()
                                .map(|segment| segment.ident.to_string())
                                .collect::<Vec<_>>()
                                .join("::")
                        });
                    let Some((_, declarations)) = item.content else {
                        continue;
                    };
                    for declaration in &declarations {
                        if let Item::Enum(enumeration) = declaration
                            && enumeration.generics.params.is_empty()
                            && enumeration
                                .attrs
                                .iter()
                                .any(|attr| attr.path().is_ident("rils_enum"))
                            && crate::decl_rils::trait_impls::parse(&enumeration.attrs)?
                                .iter()
                                .any(|path| path.is_ident("Hash"))
                        {
                            let short_name = enumeration.ident.to_string();
                            let full_path = match &module_prefix {
                                Some(prefix) => format!("{prefix}::{short_name}"),
                                None => short_name.clone(),
                            };
                            hashes.push(quote!(rils_native::HashRegistration::variant(|ty| {
                                matches!(
                                    ty,
                                    rils_syntax::Type::Named { name, arguments }
                                        if arguments.is_empty()
                                            && (name == #short_name || name == #full_path)
                                )
                            })));
                            continue;
                        }
                        if let Item::Macro(family) = &declaration
                            && (family.mac.path.is_ident("primitive_integer_family")
                                || family.mac.path.is_ident("primitive_float_family"))
                        {
                            let primitives = syn::punctuated::Punctuated::<
                                syn::Ident,
                                syn::Token![,],
                            >::parse_terminated
                                .parse2(family.mac.tokens.clone())?;
                            let type_kind = if family.mac.path.is_ident("primitive_integer_family")
                            {
                                format_ident!("Integer")
                            } else {
                                format_ident!("Float")
                            };
                            formats.extend(primitives.iter().map(|primitive| {
                                quote!(rils_native::FormatRegistration::projected::<#module::Number<#primitive>, #primitive, #module::NativeFormat>()
                                    .with_type(|ty| matches!(ty, rils_syntax::Type::#type_kind(kind)
                                        if kind.name() == stringify!(#primitive)))
                                    .with_capability(#module::format_requirements))
                            }));
                            equalities.extend(primitives.iter().map(|primitive| {
                                quote!(rils_native::EqualityRegistration::projected::<#module::Number<#primitive>, #primitive>())
                            }));
                            comparisons.extend(primitives.iter().map(|primitive| {
                                quote!(rils_native::ComparisonRegistration::projected::<#module::Number<#primitive>, #primitive>())
                            }));
                            if crate::decl_rils::trait_impls::parse(&family.attrs)?
                                .iter()
                                .any(|path| path.is_ident("Hash"))
                            {
                                hashes.extend(primitives.iter().map(|primitive| {
                                    quote!(rils_native::HashRegistration::projected::<#module::Number<#primitive>, #primitive>())
                                }));
                            }
                        }
                        let Item::Struct(structure) = declaration else {
                            continue;
                        };
                        let (instance_equalities, instance_formats) =
                            crate::decl_rils::structure::instances::registrations(
                                structure,
                                &declarations,
                            )?;
                        equalities.extend(instance_equalities);
                        formats.extend(instance_formats);
                        if structure.generics.params.is_empty()
                            && structure
                                .attrs
                                .iter()
                                .any(|attr| attr.path().is_ident("rils_struct"))
                            && crate::decl_rils::trait_impls::parse(&structure.attrs)?
                                .iter()
                                .any(|path| path.is_ident("Hash"))
                        {
                            if let Some(mapping) =
                                crate::decl_rils::structure::mapped_primitive::mapping(structure)?
                            {
                                let raw = mapping.raw;
                                let wrapper = mapping.wrapper;
                                hashes.push(quote!(rils_native::HashRegistration::of::<#raw>()));
                                hashes
                                    .push(quote!(rils_native::HashRegistration::of::<#wrapper>()));
                            } else {
                                let name = &structure.ident;
                                hashes.push(
                                    quote!(rils_native::HashRegistration::of::<#module::#name>()),
                                );
                            }
                        }
                        if !structure
                            .attrs
                            .iter()
                            .any(|attr| attr.path().is_ident("rils_struct"))
                            || !crate::decl_rils::structure::supports_layout(structure)
                        {
                            continue;
                        }
                        let ident = format_ident!(
                            "NATIVE_LAYOUT_{}",
                            structure.ident.to_string().to_uppercase()
                        );
                        layouts.push(quote!(#module::#ident));
                        if crate::decl_rils::structure::has_opaque_mapping(structure)?
                            || crate::decl_rils::structure::instances::specification(structure)?
                                .is_some()
                        {
                            let ident = format_ident!(
                                "NATIVE_ELEMENT_{}",
                                structure.ident.to_string().to_uppercase()
                            );
                            elements.push(quote!(#module::#ident));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(quote! {
        #(#dependencies)*
        #[macro_export]
        // These are source tokens for declaration consumers, including Rust-only
        // helpers; they are never evaluated in the invoking crate as Rust code.
        #[allow(clippy::crate_in_macro_def)]
        macro_rules! stdlib_definitions {
            ($emit:ident) => { $emit! { #(#call_definitions)* } };
        }
        static LAYOUTS: &[rils_native::LayoutRegistration] = &[#(#layouts),*];
        static ELEMENTS: &[rils_native::ElementRegistration] = &[#(#elements),*];
        static FORMATS: &[rils_native::FormatRegistration] = &[#(#formats),*];
        static EQUALITIES: &[rils_native::EqualityRegistration] = &[#(#equalities),*];
        static HASHES: &[rils_native::HashRegistration] = &[#(#hashes),*];
        static COMPARISONS: &[rils_native::ComparisonRegistration] = &[#(#comparisons),*];
        static REGISTRY: rils_native::NativeRegistry = rils_native::NativeRegistry::new(LAYOUTS, ELEMENTS)
            .with_formats(FORMATS).with_equalities(EQUALITIES).with_hashes(HASHES).with_comparisons(COMPARISONS);

        pub fn registry() -> &'static rils_native::NativeRegistry {
            &REGISTRY
        }
    })
}
