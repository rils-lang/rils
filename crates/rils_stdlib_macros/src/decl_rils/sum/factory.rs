//! Typed enum factories execute the declared Rust trait body.

use quote::{format_ident, quote};
use syn::{Error, ImplItem, ImplItemFn, ItemImpl, Path, ReturnType, Type};

use crate::decl_rils::{Definition, Tokens, documentation, trait_impls::ConditionalImpl};

pub(in crate::decl_rils) struct Factory {
    pub trait_path: Path,
    pub methods: Vec<ImplItemFn>,
}

impl Factory {
    pub(in crate::decl_rils) fn parse(
        implementation: &ItemImpl,
        declaration: &ConditionalImpl,
    ) -> syn::Result<Option<Self>> {
        let methods = implementation
            .items
            .iter()
            .filter_map(|item| match item {
                ImplItem::Fn(method) if method.sig.receiver().is_none() => Some(method.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        if methods.is_empty() {
            return Ok(None);
        }
        if !declaration.requirements.is_empty() {
            return Err(Error::new_spanned(
                implementation,
                "enum trait factories with language trait bounds need a trait-aware bridge",
            ));
        }
        for method in &methods {
            if !method.sig.inputs.is_empty()
                || !method.sig.generics.params.is_empty()
                || method.sig.generics.where_clause.is_some()
                || method.sig.asyncness.is_some()
                || method.sig.unsafety.is_some()
                || method.sig.abi.is_some()
                || method.sig.variadic.is_some()
                || !matches!(&method.sig.output, ReturnType::Type(_, ty)
                    if matches!(ty.as_ref(), Type::Path(path) if path.path.is_ident("Self")))
                || method.block.stmts.is_empty()
            {
                return Err(Error::new_spanned(
                    method,
                    "enum trait factory requires a non-generic zero-argument function returning Self with a Rust body",
                ));
            }
        }
        Ok(Some(Self {
            trait_path: implementation
                .trait_
                .as_ref()
                .expect("marked trait impl")
                .1
                .clone(),
            methods,
        }))
    }

    pub(in crate::decl_rils) fn name(&self) -> String {
        self.trait_path
            .segments
            .last()
            .expect("trait path")
            .ident
            .to_string()
    }

    fn symbol(&self, definition: &Definition, method: &ImplItemFn) -> String {
        let module = &definition.module;
        format!(
            "{}::{}::{}",
            quote!(#module).to_string().replace(' ', ""),
            self.name(),
            method.sig.ident
        )
    }
}

pub(in crate::decl_rils) fn members(definition: &Definition) -> Vec<Tokens> {
    definition
        .factories
        .iter()
        .flat_map(|factory| {
            factory.methods.iter().map(|method| {
                let name = method.sig.ident.to_string();
                let trait_name = factory.name();
                let symbol = factory.symbol(definition, method);
                let documentation = documentation(&method.attrs);
                quote! {
                    crate::BuiltinMember {
                        name: #name,
                        trait_name: Some(#trait_name),
                        kind: crate::BuiltinMemberKind::AssociatedFunction,
                        signature: Some(crate::BuiltinSignature {
                            parameters: &[], result: crate::TypePattern::SelfType, variadic: false,
                        }),
                        value_type: None,
                        receiver: None,
                        native_symbol: Some(#symbol),
                        native_bridge: true,
                        required: true,
                        type_parameters: &[],
                        documentation: #documentation,
                    }
                }
            })
        })
        .collect()
}

pub(super) fn native_tokens(definition: &Definition) -> Tokens {
    let owner = &definition.item.ident;
    let module = format_ident!("{}", owner.to_string().to_lowercase());
    let export = format_ident!("export_{}", module);
    let arguments = definition
        .item
        .generics
        .type_params()
        .map(|_| quote!(crate::Value))
        .collect::<Vec<_>>();
    let native_type = quote!(rils_stdlib::stdlib::#module::#owner<#(#arguments),*>);
    let output = if owner == "Option" {
        quote!(bridge.#export(result, None))
    } else {
        quote!(bridge.#export(result))
    };
    let symbols = definition
        .factories
        .iter()
        .flat_map(|factory| {
            factory
                .methods
                .iter()
                .map(|method| factory.symbol(definition, method))
        })
        .collect::<Vec<_>>();
    let calls = definition.factories.iter().flat_map(|factory| factory.methods.iter().map(|method| {
        let symbol = factory.symbol(definition, method);
        let trait_path = &factory.trait_path;
        let name = &method.sig.ident;
        let owner_name = owner.to_string();
        let output = &output;
        let native_type = &native_type;
        quote! {
            #symbol => Some((|| {
                if !arguments.is_empty() {
                    return Err(format!("{} expects no arguments, found {}", #symbol, arguments.len()));
                }
                let mut bridge = super::super::sum_native::SumBridge::from_expected(expected, #owner_name, context)?;
                let result = <#native_type as #trait_path>::#name();
                #output
            })()),
        }
    }));
    quote! {
        pub fn is_constructor_symbol(symbol: &str) -> bool {
            [#(#symbols),*].contains(&symbol)
        }
        pub fn call_constructor_symbol(
            symbol: &str,
            arguments: Vec<crate::Value>,
            context: &crate::runtime_builtins::NativeOwnedContext,
            expected: Option<&crate::Type>,
        ) -> Option<Result<crate::Value, String>> {
            match symbol { #(#calls)* _ => None }
        }
    }
}
