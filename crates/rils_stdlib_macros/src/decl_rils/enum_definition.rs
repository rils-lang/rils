//! Parse enum declarations and generate their shared source and metadata.

use super::{declaration_identity, documentation, function_definition, sum, trait_impls};
use crate::type_patterns;
use proc_macro2::TokenStream as Tokens;
use quote::{ToTokens, quote};
use sum::{supports_direct_bridge, uses_sum_adapter};
use syn::{
    Error, FnArg, ImplItem, ImplItemFn, Item, ItemEnum, ItemImpl, ItemMod, Meta, Path, ReturnType,
    Type,
};

#[cfg(test)]
#[path = "../../tests/unit/enum_factories.rs"]
mod tests;

pub(super) struct Definition {
    pub(super) module: Path,
    pub(super) item: ItemEnum,
    pub(super) methods: Vec<ImplItemFn>,
    callback_requirements:
        std::collections::HashMap<String, function_definition::callback_signature::Requirements>,
    pub(super) traits: Vec<Path>,
    pub(super) trait_impls: Vec<trait_impls::ConditionalImpl>,
    pub(super) factories: Vec<sum::factory::Factory>,
}

impl Definition {
    pub(super) fn parse(path: Path, module: &ItemMod) -> syn::Result<Self> {
        let (_, items) = module
            .content
            .as_ref()
            .ok_or_else(|| Error::new_spanned(module, "standard-library module must be inline"))?;
        let mut enums = items.iter().filter_map(|item| match item {
            Item::Enum(item) => Some(item.clone()),
            _ => None,
        });
        let item = enums
            .next()
            .ok_or_else(|| Error::new_spanned(module, "expected an enum"))?;
        if enums.next().is_some() {
            return Err(Error::new_spanned(module, "expected exactly one enum"));
        }
        let traits = trait_impls::parse(&item.attrs)?;
        if !traits.is_empty() && !item.generics.params.is_empty() {
            return Err(Error::new_spanned(
                &item,
                "generic types need a marked trait impl",
            ));
        }
        let mut methods = Vec::new();
        let mut callback_requirements = std::collections::HashMap::new();
        let mut trait_impls = Vec::new();
        let mut factories = Vec::new();
        for implementation in items.iter().filter_map(|item| match item {
            Item::Impl(item) => Some(item),
            _ => None,
        }) {
            if implementation.trait_.is_some() {
                if let Some(parsed) = trait_impls::parse_impl(
                    implementation,
                    &item.ident,
                    &item.generics,
                    item.attrs
                        .iter()
                        .any(|attr| attr.path().is_ident("rils_enum")),
                )? {
                    if let Some(factory) = sum::factory::Factory::parse(implementation, &parsed)? {
                        factories.push(factory);
                    }
                    trait_impls.push(parsed);
                }
                if implementation.items.iter().any(|item| {
                    matches!(item, ImplItem::Fn(method) if method.attrs.iter().any(|attr| attr.path().is_ident("export_rils")))
                }) {
                    return Err(Error::new_spanned(
                        implementation,
                        "#[export_rils] requires an inherent implementation",
                    ));
                }
                continue;
            }
            Self::check_impl(&item, implementation)?;
            for member in &implementation.items {
                let ImplItem::Fn(method) = member else {
                    continue;
                };
                let Some(export_attribute) = method
                    .attrs
                    .iter()
                    .find(|attr| attr.path().is_ident("export_rils"))
                else {
                    continue;
                };
                if !matches!(export_attribute.meta, Meta::Path(_)) {
                    return Err(Error::new_spanned(
                        export_attribute,
                        "#[export_rils] does not take arguments",
                    ));
                }
                if method.block.stmts.is_empty() {
                    return Err(Error::new_spanned(
                        method,
                        "native method needs a Rust body",
                    ));
                }
                callback_requirements.insert(
                    method.sig.ident.to_string(),
                    function_definition::callback_signature::Requirements::from_signature(
                        &method.sig,
                    ),
                );
                let method = function_definition::callback_signature::expose_method(method)?;
                sum::contracts::validate(&item, implementation, &method)?;
                methods.push(method);
            }
        }
        if methods.is_empty()
            && !item
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("rils_enum"))
        {
            return Err(Error::new_spanned(
                module,
                "definition needs a #[export_rils] method",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for name in traits
            .iter()
            .map(|path| path.segments[0].ident.to_string())
            .chain(trait_impls.iter().map(|item| item.trait_name.clone()))
        {
            if !seen.insert(name.clone()) {
                return Err(Error::new_spanned(
                    module,
                    format!("duplicate {name} trait marker"),
                ));
            }
        }
        if seen.contains("Copy") && !seen.contains("Clone") {
            return Err(Error::new_spanned(
                module,
                "Copy requires a marked Clone implementation",
            ));
        }
        Ok(Self {
            module: path,
            item,
            methods,
            callback_requirements,
            traits,
            trait_impls,
            factories,
        })
    }

    fn check_impl(item: &ItemEnum, implementation: &ItemImpl) -> syn::Result<()> {
        let Type::Path(target) = implementation.self_ty.as_ref() else {
            return Err(Error::new_spanned(
                &implementation.self_ty,
                "expected enum impl target",
            ));
        };
        if target
            .path
            .segments
            .last()
            .is_none_or(|part| part.ident != item.ident)
            || implementation.generics.type_params().count() != item.generics.type_params().count()
        {
            return Err(Error::new_spanned(
                target,
                "impl must target the declared enum",
            ));
        }
        Ok(())
    }
}

pub(super) fn rils_source(definition: &Definition) -> String {
    fn docs(attributes: &[syn::Attribute], indent: &str) -> String {
        documentation(attributes)
            .lines()
            .map(|line| format!("{indent}/// {line}\n"))
            .collect()
    }

    let item = &definition.item;
    let generic_names = item
        .generics
        .type_params()
        .map(|parameter| parameter.ident.to_string())
        .collect::<Vec<_>>();
    let generics = if generic_names.is_empty() {
        String::new()
    } else {
        format!("<{}>", generic_names.join(", "))
    };
    let mut source = docs(&item.attrs, "");
    source.push_str(&format!("pub enum {}{} {{\n", item.ident, generics));
    for variant in &item.variants {
        source.push_str(&docs(&variant.attrs, "    "));
        source.push_str(&format!("    {}", variant.ident));
        if let syn::Fields::Unnamed(fields) = &variant.fields {
            let field_types = fields
                .unnamed
                .iter()
                .map(|field| field.ty.to_token_stream().to_string())
                .collect::<Vec<_>>();
            source.push_str(&format!("({})", field_types.join(", ")));
        }
        source.push_str(",\n");
    }
    source.push_str("}\n\n");
    source.push_str(&format!("impl{} {}{} {{\n", generics, item.ident, generics));
    for method in &definition.methods {
        let requirements = &definition.callback_requirements[&method.sig.ident.to_string()];
        for line in requirements
            .documentation(documentation(&method.attrs))
            .lines()
        {
            source.push_str(&format!("    /// {line}\n"));
        }
        let mut signature = method.sig.clone();
        signature.generics.where_clause = None;
        let signature = signature
            .to_token_stream()
            .to_string()
            .replace("String", "string");
        source.push_str(&format!("    {signature} {{}}\n\n"));
    }
    source.push_str("}\n");
    for factory in &definition.factories {
        source.push_str(&format!(
            "impl{} {} for {}{} {{\n",
            generics,
            factory.name(),
            item.ident,
            generics
        ));
        for method in &factory.methods {
            source.push_str(&docs(&method.attrs, "    "));
            let signature = &method.sig;
            source.push_str(&format!("    {} {{}}\n", quote!(#signature)));
        }
        source.push_str("}\n");
    }
    source
}

pub(super) fn metadata_tokens(definition: &Definition) -> syn::Result<Tokens> {
    let module = &definition.module;
    let source = rils_source(definition);
    let (path, backend) = declaration_identity(module, &definition.item.ident.to_string());
    let implementations = trait_impls::tokens(&path, &definition.traits, &definition.trait_impls);
    let type_documentation = documentation(&definition.item.attrs);
    let type_generics = definition
        .item
        .generics
        .type_params()
        .map(|parameter| parameter.ident.to_string())
        .collect::<Vec<_>>();
    let variants = definition
        .item
        .variants
        .iter()
        .map(|variant| {
            let name = variant.ident.to_string();
            let documentation = documentation(&variant.attrs);
            let value_type = match &variant.fields {
                syn::Fields::Unit => quote!(TypePattern::Unit),
                syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                    type_patterns::tokens(&fields.unnamed.first().expect("one field").ty)?
                }
                _ => {
                    return Err(Error::new_spanned(
                        variant,
                        "only unit and single-field tuple variants are supported",
                    ));
                }
            };
            Ok(quote! {
                crate::BuiltinMember {
                    name: #name,
                    kind: crate::BuiltinMemberKind::Variant,
                    trait_name: None,
                    signature: None,
                    value_type: Some(#value_type),
                    receiver: None,
                    native_symbol: None,
                    native_bridge: false,
                    required: false,
                    borrows_from_receiver_only: false,
                    type_parameters: &[],
                    documentation: #documentation,
                }
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let methods = definition
        .methods
        .iter()
        .map(|method| {
            if !matches!(method.vis, syn::Visibility::Public(_)) {
                return Err(Error::new_spanned(
                    &method.sig,
                    "standard-library methods must be public",
                ));
            }
            let name = method.sig.ident.to_string();
            let requirements = &definition.callback_requirements[&method.sig.ident.to_string()];
            let documentation = requirements.documentation(documentation(&method.attrs));
            let parameter_capabilities = requirements.tokens();
            let names = super::parameter_names(&method.sig);
            let id_path = format!("{}::{name}", quote!(#module).to_string().replace(' ', ""));
            if !supports_direct_bridge(&definition.item, method) {
                return Err(Error::new_spanned(
                    &method.sig,
                    "exported method signature has no native conversion; implement its bridge",
                ));
            }
            let native_symbol = quote!(Some(#id_path));
            let receiver = method.sig.receiver().ok_or_else(|| {
                Error::new_spanned(&method.sig, "native methods require a receiver")
            })?;
            let receiver_mode = if receiver.reference.is_some() {
                if receiver.mutability.is_some() {
                    quote!(crate::ReceiverMode::Mutable)
                } else {
                    quote!(crate::ReceiverMode::Shared)
                }
            } else {
                quote!(crate::ReceiverMode::Owned)
            };
            let parameters = method
                .sig
                .inputs
                .iter()
                .skip(1)
                .map(|input| match input {
                    FnArg::Typed(parameter) => type_patterns::tokens(&parameter.ty),
                    _ => Err(Error::new_spanned(input, "unexpected receiver")),
                })
                .collect::<syn::Result<Vec<_>>>()?;
            let result = match &method.sig.output {
                ReturnType::Default => quote!(TypePattern::Unit),
                ReturnType::Type(_, ty) => type_patterns::tokens(ty)?,
            };
            let type_parameters = method
                .sig
                .generics
                .type_params()
                .map(|parameter| parameter.ident.to_string())
                .collect::<Vec<_>>();
            let native_bridge = uses_sum_adapter(&definition.item, method);
            Ok(quote! {
                crate::BuiltinMember {
                    name: #name,
                    kind: crate::BuiltinMemberKind::Method,
                    trait_name: None,
                    signature: Some(crate::BuiltinSignature {
                        parameter_capabilities: #parameter_capabilities,
                        parameter_names: &[#(#names),*],
                        parameters: &[#(#parameters),*],
                        result: #result,
                        variadic: false,
                    }),
                    value_type: None,
                    receiver: Some(#receiver_mode),
                    native_symbol: #native_symbol,
                    native_bridge: #native_bridge,
                    required: true,
                    borrows_from_receiver_only: false,
                    type_parameters: &[#(#type_parameters),*],
                    documentation: #documentation,
                }
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let factories = sum::factory::members(definition);
    let layout_fields = definition
        .item
        .variants
        .iter()
        .flat_map(|variant| variant.fields.iter())
        .map(|field| type_patterns::with_parameters(&field.ty, &type_generics))
        .collect::<syn::Result<Vec<_>>>()?;
    Ok(quote! {
        use crate::TypePattern;
        pub const DECLARATION: crate::BuiltinDeclaration = crate::BuiltinDeclaration {
            structural_sequence: None,
            path: #path,
            kind: crate::BuiltinKind::Enum,
            opaque_native: false,
            fundamental: false,
            layout: Some(crate::BuiltinLayout::Inline(&[#(#layout_fields),*])),
            native_instances: &[],
            entry: None,
            syntax_constructors: &[],
            source: Some(#source),
            supertraits: &[],
            trait_impls: #implementations,
            type_parameters: &[#(#type_generics),*],
            members: &[#(#variants,)* #(#methods,)* #(#factories),*],
            signature: None,
            native_symbol: None,
            backend: #backend,
            documentation: #type_documentation,
        };
        pub const DECLARATIONS: &[crate::BuiltinDeclaration] = &[DECLARATION];
    })
}
