//! Explicitly exported declarations in a Rust module.

use std::collections::BTreeSet;

use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{Attribute, Error, ImplItem, Item, ItemImpl, ItemMod, Path, Type};

use super::{structure, trait_definition, trait_impls};

struct DeriveMarker {
    name: syn::Ident,
    fields: Vec<Path>,
}

impl syn::parse::Parse for DeriveMarker {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let name = input.parse()?;
        let mut fields = Vec::new();
        if input.peek(syn::Token![,]) {
            input.parse::<syn::Token![,]>()?;
            let marker: syn::Ident = input.parse()?;
            if marker != "fields" {
                return Err(Error::new_spanned(marker, "expected fields(...)"));
            }
            let content;
            syn::parenthesized!(content in input);
            fields = content
                .parse_terminated(Path::parse_mod_style, syn::Token![,])?
                .into_iter()
                .collect();
            if fields.is_empty() {
                return Err(content.error("fields requires at least one trait"));
            }
        }
        if !input.is_empty() {
            return Err(input.error("unexpected derive marker arguments"));
        }
        Ok(Self { name, fields })
    }
}

const MARKERS: [&str; 4] = ["rils_struct", "rils_enum", "rils_trait", "rils_fn"];

pub(super) fn has_export_markers(module: &ItemMod) -> bool {
    module.content.as_ref().is_some_and(|(_, items)| {
        items.iter().any(|item| {
            item_attrs(item)
                .is_some_and(|attrs| MARKERS.iter().any(|marker| has_attr(attrs, marker)))
        })
    })
}

fn item_attrs(item: &Item) -> Option<&[Attribute]> {
    match item {
        Item::Struct(item) => Some(&item.attrs),
        Item::Enum(item) => Some(&item.attrs),
        Item::Trait(item) => Some(&item.attrs),
        Item::Impl(item) => Some(&item.attrs),
        Item::Fn(item) => Some(&item.attrs),
        _ => None,
    }
}

fn has_attr(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident(name))
}

fn snake_case(name: &str) -> String {
    let characters = name.chars().collect::<Vec<_>>();
    let mut result = String::new();
    for (index, character) in characters.iter().copied().enumerate() {
        if character.is_uppercase()
            && index > 0
            && (characters[index - 1].is_lowercase()
                || characters[index - 1].is_ascii_digit()
                || characters
                    .get(index + 1)
                    .is_some_and(|next| next.is_lowercase()))
        {
            result.push('_');
        }
        result.extend(character.to_lowercase());
    }
    if let Some(rest) = result.strip_prefix("b_tree_") {
        format!("btree_{rest}")
    } else {
        result
    }
}

fn target_name(item: &ItemImpl) -> Option<&syn::Ident> {
    let Type::Path(target) = item.self_ty.as_ref() else {
        return None;
    };
    if target.qself.is_some() || target.path.segments.len() != 1 {
        return None;
    }
    target.path.segments.last().map(|segment| &segment.ident)
}

pub(crate) fn marker_path(
    attrs: &[Attribute],
    marker: &str,
    module: &Path,
    name: &syn::Ident,
) -> syn::Result<Path> {
    let matching = attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident(marker))
        .collect::<Vec<_>>();
    let attribute = matching.first().expect("export marker is present");
    if matching.len() != 1 {
        return Err(Error::new_spanned(
            attribute,
            "duplicate Rils export marker",
        ));
    }
    if !matches!(attribute.meta, syn::Meta::Path(_)) {
        return Err(Error::new_spanned(
            attribute,
            "Rils export marker does not accept arguments",
        ));
    }
    let segment_name = snake_case(&name.to_string());
    let segment = syn::parse_str::<syn::Ident>(&segment_name)
        .unwrap_or_else(|_| format_ident!("r#{segment_name}"));
    Ok(syn::parse_quote!(#module::#segment))
}

pub(crate) enum NativeDeclaration {
    Type {
        path: Path,
        module: ItemMod,
    },
    Function {
        path: Path,
        function: Box<syn::ItemFn>,
    },
    Trait {
        path: Path,
        item: Box<syn::ItemTrait>,
    },
}

/// Use the same declaration identity and impl selection as the exported callback macros.
pub(crate) fn native_declarations(
    path: &Path,
    module: &ItemMod,
) -> syn::Result<Vec<NativeDeclaration>> {
    let Some((_, items)) = &module.content else {
        return Err(Error::new_spanned(
            module,
            "Rils declaration module must be inline",
        ));
    };
    if super::primitive::contains_mapping(module) {
        // A numeric family owns its instance list and shared method templates.
        // Keep that declaration together so its bridge selects supported exports.
        return Ok(vec![NativeDeclaration::Type {
            path: path.clone(),
            module: module.clone(),
        }]);
    }
    let mut declarations = Vec::new();
    for item in items {
        if let Item::Trait(item) = item
            && has_attr(&item.attrs, "rils_trait")
        {
            declarations.push(NativeDeclaration::Trait {
                path: marker_path(&item.attrs, "rils_trait", path, &item.ident)?,
                item: Box::new(item.clone()),
            });
            continue;
        }
        let (attrs, marker, name) = match item {
            Item::Struct(item) if has_attr(&item.attrs, "rils_struct") => {
                (&item.attrs, "rils_struct", &item.ident)
            }
            Item::Enum(item) if has_attr(&item.attrs, "rils_enum") => {
                (&item.attrs, "rils_enum", &item.ident)
            }
            Item::Fn(item) if has_attr(&item.attrs, "rils_fn") => {
                (&item.attrs, "rils_fn", &item.sig.ident)
            }
            _ => continue,
        };
        let id_path = marker_path(attrs, marker, path, name)?;
        declarations.push(if let Item::Fn(function) = item {
            NativeDeclaration::Function {
                path: id_path,
                function: Box::new(function.clone()),
            }
        } else {
            NativeDeclaration::Type {
                path: id_path,
                module: selected_module(module, item, name, path),
            }
        });
    }
    Ok(declarations)
}

fn selected_module(module: &ItemMod, item: &Item, name: &syn::Ident, namespace: &Path) -> ItemMod {
    let mut filtered = module.clone();
    filtered.content.as_mut().expect("inline module").1 = module
        .content
        .as_ref()
        .expect("inline module")
        .1
        .iter()
        .filter(|candidate| match candidate {
            Item::Impl(implementation) => {
                !has_attr(&implementation.attrs, "rils_source_impl")
                    && target_name(implementation) == Some(name)
            }
            _ => std::ptr::eq(*candidate, item),
        })
        .cloned()
        .collect();
    // Standalone declaration consumers need the same explicit cursor directory
    // as the aggregate registry. Keep sibling declarations as syntax context,
    // without generating their bodies or registrations in the target bridge.
    let cursor_context = module.content.as_ref().expect("inline module").1.iter().filter(|candidate| {
        matches!(candidate, Item::Struct(item)
            if item.ident != *name
                && structure::storage::kind(item).ok().flatten() == Some(structure::storage::Kind::Cursor))
    }).collect::<Vec<_>>();
    if !cursor_context.is_empty() {
        filtered
            .content
            .as_mut()
            .expect("inline module")
            .1
            .push(syn::parse_quote! {
                #[rils_cursor_namespace(#namespace)]
                mod __rils_cursor_declarations { #(#cursor_context)* }
            });
    }
    filtered
}

pub(super) fn expand_definition(path: Path, module: ItemMod) -> TokenStream {
    match expand(path, module) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

fn expand(path: Path, module: ItemMod) -> syn::Result<proc_macro2::TokenStream> {
    // Layout registrations belong to rils_stdlib; decl_rils is also used by
    // standalone macro fixtures that do not depend on the value runtime.
    let emit_layouts = std::env::var("CARGO_PKG_NAME").as_deref() == Ok("rils_stdlib");
    expand_with_layouts(path, module, emit_layouts)
}

fn expand_with_layouts(
    path: Path,
    module: ItemMod,
    emit_layouts: bool,
) -> syn::Result<proc_macro2::TokenStream> {
    let Some((_, items)) = &module.content else {
        return Err(Error::new_spanned(
            &module,
            "Rils declaration module must be inline",
        ));
    };
    let mut callbacks = Vec::new();
    let mut exported = BTreeSet::new();
    let mut mapped_primitives = BTreeSet::new();
    let mut trait_aliases = Vec::new();
    let mut derived = BTreeSet::new();
    let mut derive_constants = Vec::new();
    let mut trait_checks = Vec::new();
    let mut layout_declarations = Vec::new();
    let mut native_helpers = super::native_bridge::outputs(&module, &path)?;

    structure::storage::validate_module_parameters(items)?;

    for item in items {
        let Some(attrs) = item_attrs(item) else {
            continue;
        };
        let bound_markers = attrs
            .iter()
            .filter(|attr| attr.path().is_ident("rils_bound"))
            .collect::<Vec<_>>();
        if let Some(marker) = bound_markers.first()
            && (bound_markers.len() != 1
                || !matches!(marker.meta, syn::Meta::Path(_))
                || !matches!(item, Item::Enum(_))
                || !has_attr(attrs, "rils_enum"))
        {
            return Err(Error::new_spanned(
                marker,
                "#[rils_bound] requires one argument-free marker on a #[rils_enum]",
            ));
        }
        if let Item::Struct(item) = item {
            structure::fundamental::declared(item)?;
            structure::instances::specification(item)?;
            if has_attr(attrs, "rils_struct") {
                structure::layout_contract::tokens(item)?;
            }
        }
        if has_attr(attrs, "rils_layout") && !matches!(item, Item::Struct(_)) {
            return Err(Error::new_spanned(
                item,
                "#[rils_layout] is supported only on a #[rils_struct]",
            ));
        }
        if has_attr(attrs, "rils_fundamental") && !matches!(item, Item::Struct(_)) {
            return Err(Error::new_spanned(
                item,
                "#[rils_fundamental] is supported only on a #[rils_struct]",
            ));
        }
        if let Item::Struct(item) = item
            && has_attr(attrs, "rils_layout")
            && !has_attr(attrs, "rils_struct")
        {
            structure::layout_contract::tokens(item)?;
        }
        if has_attr(attrs, "rils_native") {
            let Item::Struct(structure) = item else {
                return Err(Error::new_spanned(
                    item,
                    "#[rils_native] is supported only on a #[rils_struct]",
                ));
            };
            structure::opaque::parameter(structure)?;
        }
        let markers = MARKERS
            .iter()
            .filter(|marker| has_attr(attrs, marker))
            .collect::<Vec<_>>();
        if markers.len() > 1 {
            return Err(Error::new_spanned(
                item,
                "one Rils export marker is allowed per item",
            ));
        }
        let Some(marker) = markers.first() else {
            continue;
        };
        let marker = **marker;
        let (name, is_trait, is_function) = match (marker, item) {
            ("rils_struct", Item::Struct(value)) => (&value.ident, false, false),
            ("rils_enum", Item::Enum(value)) => (&value.ident, false, false),
            ("rils_trait", Item::Trait(value)) => (&value.ident, true, false),
            ("rils_fn", Item::Fn(value)) => (&value.sig.ident, false, true),
            _ => {
                return Err(Error::new_spanned(
                    item,
                    "Rils export marker does not match item kind",
                ));
            }
        };
        let public = match item {
            Item::Struct(value) => matches!(value.vis, syn::Visibility::Public(_)),
            Item::Enum(value) => matches!(value.vis, syn::Visibility::Public(_)),
            Item::Trait(value) => matches!(value.vis, syn::Visibility::Public(_)),
            Item::Fn(value) => matches!(value.vis, syn::Visibility::Public(_)),
            _ => unreachable!(),
        };
        if !public {
            return Err(Error::new_spanned(
                item,
                "exported Rils declarations must be public",
            ));
        }
        if !exported.insert(name.to_string()) {
            return Err(Error::new_spanned(item, "duplicate exported Rils name"));
        }
        let id_path = marker_path(attrs, marker, &path, name)?;
        let callback = if is_function {
            let parts = id_path
                .segments
                .iter()
                .map(|part| part.ident.to_string())
                .collect::<Vec<_>>();
            format_ident!("{}_definition", parts.join("_"))
        } else {
            format_ident!("{}_definition", name.to_string().to_lowercase())
        };
        if is_trait {
            let Item::Trait(trait_item) = item else {
                unreachable!()
            };
            let rust = trait_definition::mixed_trait_binding(id_path.clone(), trait_item.clone())?;
            trait_aliases.push((name.clone(), rust));
            callbacks.push(quote! {
                #[macro_export]
                macro_rules! #callback {
                    ($emit:ident) => { $emit! { #id_path; #trait_item } };
                }
            });
        } else if is_function {
            let Item::Fn(function) = item else {
                unreachable!()
            };
            if function.block.stmts.is_empty() {
                return Err(Error::new_spanned(
                    function,
                    "exported Rils function requires a Rust body",
                ));
            }
            if let Some(helper) =
                super::function_definition::ordinary_helper(id_path.clone(), function.clone())?
            {
                native_helpers.push(syn::parse2(helper)?);
                let helper = format_ident!("__rils_bridge_{}", function.sig.ident);
                let module_name = &module.ident;
                layout_declarations.push(quote!(#[doc(hidden)] pub use #module_name::#helper;));
            }
            callbacks.push(quote! {
                #[macro_export]
                macro_rules! #callback {
                    ($emit:ident) => { $emit! { #id_path; #function } };
                }
            });
        } else {
            let traits = trait_impls::parse(attrs)?;
            if !traits.is_empty() {
                let module_name = &module.ident;
                let item_type: Type = syn::parse_quote!(#module_name::#name);
                trait_checks.push(trait_impls::checks(&item_type, &traits));
            }
            let filtered = selected_module(&module, item, name, &path);
            if let Item::Enum(item) = item {
                let definition = super::Definition::parse(id_path.clone(), &filtered)?;
                if !definition.methods.is_empty()
                    || !definition.factories.is_empty()
                    || has_attr(&item.attrs, "rils_bound")
                {
                    let helper = super::sum::helper_name(item);
                    let module_name = &module.ident;
                    let generated =
                        syn::parse2::<syn::File>(super::sum::declaration_helpers(&definition)?)?;
                    native_helpers.extend(generated.items);
                    layout_declarations.push(quote!(#[doc(hidden)] pub use #module_name::#helper;));
                }
            }
            let opaque = if let Item::Struct(structure) = item {
                structure::has_opaque_mapping(structure)?
            } else {
                false
            };
            let finite = if let Item::Struct(item) = item {
                structure::instances::specification(item)?.is_some()
            } else {
                false
            };
            if finite {
                layout_declarations.push(structure::instances::implementations(
                    id_path.clone(),
                    filtered.clone(),
                )?);
            }
            if opaque {
                layout_declarations.push(structure::opaque::implementation(
                    id_path.clone(),
                    filtered.clone(),
                )?);
            }
            callbacks.push(quote! {
                #[macro_export]
                macro_rules! #callback {
                    ($emit:ident) => { $emit! { #id_path; #filtered } };
                }
            });
            if emit_layouts
                && !super::str_slice::is_str(&id_path)
                && let Item::Struct(structure) = item
                && structure::supports_layout(structure)
            {
                let layout_module = format_ident!("{}_layout", snake_case(&name.to_string()));
                let registration =
                    format_ident!("NATIVE_LAYOUT_{}", name.to_string().to_uppercase());
                let element_registration = (opaque || finite).then(|| {
                    let registration = format_ident!("NATIVE_ELEMENT_{}", name.to_string().to_uppercase());
                    quote! {
                        pub const #registration: rils_native::ElementRegistration = rils_native::ElementRegistration {
                            matches: #layout_module::matches,
                            clone_borrowed: #layout_module::clone_borrowed,
                        };
                    }
                });
                layout_declarations.push(quote! {
                    pub mod #layout_module {
                        use rils_stdlib_macros::decl_rils_layout;
                        #callback!(decl_rils_layout);
                    }
                    pub const #registration: rils_native::LayoutRegistration = rils_native::LayoutRegistration {
                        matches: #layout_module::matches,
                        layout: #layout_module::layout,
                    };
                    #element_registration
                });
            }
        }
    }
    let source_impls = items
        .iter()
        .filter_map(|item| match item {
            Item::Impl(item) => Some(super::source_impl::is_source(item)),
            _ => None,
        })
        .collect::<syn::Result<Vec<_>>>()?;
    if exported.is_empty()
        && !source_impls.contains(&true)
        && !has_attr(&module.attrs, "rils_context_entry")
    {
        return Err(Error::new_spanned(
            &module,
            "expected a marked Rils declaration",
        ));
    }
    for item in items {
        if let Item::Struct(value) = item {
            if let Some(mapping) = structure::mapped_primitive::mapping(value)?
                && !mapped_primitives.insert(mapping.name)
            {
                return Err(Error::new_spanned(
                    value,
                    "duplicate language primitive mapping",
                ));
            }
            if has_attr(&value.attrs, "rils_impl") && !has_attr(&value.attrs, "rils_struct") {
                return Err(Error::new_spanned(
                    value,
                    "#[rils_impl] type must be marked #[rils_struct]",
                ));
            }
        }
        if let Item::Enum(value) = item {
            if has_attr(&value.attrs, "rils_impl") && !has_attr(&value.attrs, "rils_enum") {
                return Err(Error::new_spanned(
                    value,
                    "#[rils_impl] type must be marked #[rils_enum]",
                ));
            }
        }
        let Item::Impl(implementation) = item else {
            continue;
        };
        if super::source_impl::is_source(implementation)? {
            super::source_impl::Definition::parse(&path, implementation)?;
            continue;
        }
        let Some(target) = target_name(implementation) else {
            continue;
        };
        if !has_attr(&implementation.attrs, "rils_impl")
            && implementation.items.iter().any(|member| matches!(member, ImplItem::Type(associated) if has_attr(&associated.attrs, "rils_associated"))) {
            return Err(Error::new_spanned(implementation, "#[rils_associated] requires an exported #[rils_impl]"));
        }
        if has_attr(&implementation.attrs, "rils_impl") {
            if !exported.contains(&target.to_string())
                || trait_aliases.iter().any(|(name, _)| name == target)
            {
                return Err(Error::new_spanned(
                    implementation,
                    "#[rils_impl] target must be an exported type",
                ));
            }
            let trait_path = &implementation
                .trait_
                .as_ref()
                .ok_or_else(|| {
                    Error::new_spanned(implementation, "#[rils_impl] requires a trait impl")
                })?
                .1;
            if trait_path.segments.is_empty() {
                return Err(Error::new_spanned(trait_path, "expected a Rils trait name"));
            }
        }
        if !exported.contains(&target.to_string())
            && implementation.items.iter().any(|member| matches!(member, ImplItem::Fn(method) if has_attr(&method.attrs, "export_rils")))
        {
            return Err(Error::new_spanned(implementation, "#[export_rils] target must be exported"));
        }
        if implementation.trait_.is_some()
            && implementation.items.iter().any(|member| matches!(member, ImplItem::Fn(method) if has_attr(&method.attrs, "export_rils")))
        {
            return Err(Error::new_spanned(implementation, "#[export_rils] is only allowed on inherent impl methods; export a trait impl with #[rils_impl] on the impl block"));
        }
    }

    let mut emitted = module.clone();
    emitted
        .attrs
        .retain(|attr| !attr.path().is_ident("rils_context_entry"));
    let (_, emitted_items) = emitted.content.as_mut().expect("inline module");
    let mut shadow_functions = Vec::new();
    for item in emitted_items.iter_mut() {
        match item {
            Item::Struct(value) => {
                if let Some(mapping) = structure::mapped_primitive::mapping(value)? {
                    shadow_functions
                        .extend(structure::mapped_primitive::conversions(value, &mapping));
                }
                structure::storage::parameter(value)?;
                structure::storage::strip_markers(&mut value.generics);
                value.attrs.retain(|attr| {
                    !attr.path().is_ident("rils_input")
                        && !attr.path().is_ident("rils_struct")
                        && !attr.path().is_ident("rils_impl")
                        && !attr.path().is_ident("rils_native")
                        && !attr.path().is_ident("rils_layout")
                        && !attr.path().is_ident("rils_fundamental")
                        && !attr.path().is_ident("rils_instances")
                        && !attr.path().is_ident("rils_syntax")
                        && !attr.path().is_ident("rils_format")
                        && !attr.path().is_ident("rils_primitive")
                        && !attr.path().is_ident("rils_target")
                });
            }
            Item::Enum(value) => value.attrs.retain(|attr| {
                !attr.path().is_ident("rils_input")
                    && !attr.path().is_ident("rils_enum")
                    && !attr.path().is_ident("rils_bound")
                    && !attr.path().is_ident("rils_impl")
            }),
            Item::Trait(value) if has_attr(&value.attrs, "rils_trait") => {
                if !value.generics.params.is_empty() {
                    value
                        .attrs
                        .retain(|attr| !attr.path().is_ident("rils_trait"));
                    for item in &mut value.items {
                        if let syn::TraitItem::Fn(method) = item {
                            method.attrs.retain(|attr| {
                                !attr.path().is_ident("rils_context")
                                    && !attr.path().is_ident("rils_callback")
                                    && !attr.path().is_ident("rils_callback_receiver")
                            });
                        }
                    }
                    continue;
                }
                let (name, rust) = trait_aliases
                    .iter()
                    .find(|(name, _)| name == &value.ident)
                    .expect("validated trait");
                *item = syn::parse_quote!(pub use #rust as #name;);
            }
            Item::Impl(value) => {
                if super::source_impl::is_source(value)? {
                    let implementation = super::source_impl::Definition::parse(&path, value)?;
                    *item = syn::parse2(implementation.rust_check()?)?;
                    continue;
                }
                let context_owner = items.iter().find_map(|item| match item {
                    Item::Struct(item)
                        if target_name(value) == Some(&item.ident)
                            && has_attr(&item.attrs, "rils_struct") =>
                    {
                        Some(item)
                    }
                    _ => None,
                });
                let supports_context = context_owner.is_some();
                let supports_sequence_context = context_owner
                    .map(structure::storage::kind)
                    .transpose()?
                    .flatten()
                    .is_some_and(|kind| matches!(kind, structure::storage::Kind::Sequence));
                for item in &value.items {
                    if let syn::ImplItem::Fn(method) = item
                        && has_attr(&method.attrs, "rils_context")
                        && (!(value.trait_.is_some() && has_attr(&value.attrs, "rils_impl"))
                            && !has_attr(&method.attrs, "export_rils")
                            || !supports_context)
                    {
                        return Err(Error::new_spanned(
                            method,
                            "#[rils_context] requires an exported method on a struct using the general struct bridge",
                        ));
                    }
                    if let syn::ImplItem::Fn(method) = item
                        && has_attr(&method.attrs, "rils_sequence_context")
                        && (!(value.trait_.is_some() && has_attr(&value.attrs, "rils_impl"))
                            && !has_attr(&method.attrs, "export_rils")
                            || !supports_sequence_context)
                    {
                        return Err(Error::new_spanned(
                            method,
                            "#[rils_sequence_context] requires an exported method on sequence storage",
                        ));
                    }
                }
                value.attrs.retain(|attr| {
                    !attr.path().is_ident("rils_impl") && !attr.path().is_ident("rils_where")
                });
                let mut shadow_methods = Vec::new();
                let sum = target_name(value).is_some_and(|name| items.iter().any(|item|
                    matches!(item, Item::Enum(item) if item.ident == *name && has_attr(&item.attrs, "rils_enum"))));
                for member in &mut value.items {
                    if let ImplItem::Type(associated) = member {
                        associated
                            .attrs
                            .retain(|attr| !attr.path().is_ident("rils_associated"));
                    }
                    if let ImplItem::Fn(method) = member {
                        structure::storage::strip_parameter_markers(&mut method.sig);
                        if has_attr(&method.attrs, "export_rils")
                            && let Some(shadow) =
                                super::function_definition::callback_signature::shadow_method(
                                    method,
                                )?
                        {
                            shadow_methods.push(ImplItem::Fn(shadow));
                        } else if has_attr(&method.attrs, "export_rils")
                            && sum
                            && let Some(shadow) = super::sum::fallible::method(method)
                        {
                            shadow_methods.push(ImplItem::Fn(shadow));
                        }
                        method.attrs.retain(|attr| {
                            !attr.path().is_ident("export_rils")
                                && !attr.path().is_ident("rils_return")
                                && !attr.path().is_ident("rils_where")
                                && !attr.path().is_ident("rils_context")
                                && !attr.path().is_ident("rils_sequence_context")
                                && !attr.path().is_ident("rils_callback_fixed")
                                && !attr.path().is_ident("rils_callback_receiver")
                                && !attr.path().is_ident("rils_key_ref")
                                && !attr.path().is_ident("rils_receiver_only_borrow")
                        });
                    }
                }
                value.items.extend(shadow_methods);
            }
            Item::Fn(function) if has_attr(&function.attrs, "rils_derive") => {
                let markers = function
                    .attrs
                    .iter()
                    .filter(|attr| attr.path().is_ident("rils_derive"))
                    .collect::<Vec<_>>();
                let attr = markers[0];
                if markers.len() != 1 {
                    return Err(Error::new_spanned(
                        attr,
                        "one #[rils_derive] marker is allowed per function",
                    ));
                }
                let marker: DeriveMarker = attr.parse_args()?;
                let trait_name = marker.name;
                let field_traits = marker
                    .fields
                    .iter()
                    .map(|path| {
                        path.segments
                            .iter()
                            .map(|segment| segment.ident.to_string())
                            .collect::<Vec<_>>()
                            .join("::")
                    })
                    .collect::<Vec<_>>();
                if !exported.contains(&trait_name.to_string())
                    || !trait_aliases.iter().any(|(name, _)| name == &trait_name)
                {
                    return Err(Error::new_spanned(
                        attr,
                        "derive target must be an exported trait",
                    ));
                }
                if !derived.insert(trait_name.to_string()) {
                    return Err(Error::new_spanned(attr, "duplicate derive for trait"));
                }
                let const_name = format_ident!("DERIVE_{}", trait_name.to_string().to_uppercase());
                let function_name = &function.sig.ident;
                let trait_string = trait_name.to_string();
                let expand = match function.sig.inputs.len() {
                    1 => quote!(|statement, _scope| #function_name(statement)),
                    2 => quote!(#function_name),
                    _ => {
                        return Err(Error::new_spanned(
                            &function.sig,
                            "derive handler expects a declaration and optionally its lexical scope",
                        ));
                    }
                };
                derive_constants.push(quote! {
                    pub const #const_name: rils_syntax::derive::NativeDeriveDefinition =
                        rils_syntax::derive::NativeDeriveDefinition {
                            name: #trait_string,
                            field_traits: &[#(#field_traits),*],
                            expand: #expand,
                        };
                });
                function
                    .attrs
                    .retain(|attr| !attr.path().is_ident("rils_derive"));
            }
            Item::Fn(function) => {
                if has_attr(&function.attrs, "rils_fn")
                    && let Some(shadow) =
                        super::function_definition::callback_signature::shadow_function(function)?
                {
                    shadow_functions.push(Item::Fn(shadow));
                }
                function.attrs.retain(|attr| {
                    !attr.path().is_ident("rils_fn") && !attr.path().is_ident("rils_variadic")
                });
            }
            _ => {}
        }
    }
    for derived in derive_constants {
        emitted_items.push(syn::parse2(derived)?);
    }
    emitted_items.extend(shadow_functions);
    emitted_items.extend(native_helpers);
    Ok(quote! { #emitted #(#trait_checks)* #(#callbacks)* #(#layout_declarations)* })
}

#[cfg(test)]
#[path = "../../tests/unit/context_marker.rs"]
mod context_marker_tests;

#[cfg(test)]
#[path = "../../tests/unit/export_module.rs"]
mod tests;
