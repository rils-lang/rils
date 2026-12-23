//! Native declaration support for the built-in `string` primitive.

use crate::native_entries::Table;
use proc_macro::TokenStream;
use quote::{ToTokens, quote};
use syn::{Error, FnArg, ItemMod, Path, ReturnType};

use crate::type_patterns;

mod definition;
mod owned;
use definition::Definition;

pub(super) fn is_string(path: &Path) -> bool {
    path.to_token_stream().to_string().replace(' ', "") == "core::string::string"
}

pub(super) fn expand_layout(path: Path, module: ItemMod) -> TokenStream {
    match Definition::parse(path, module) {
        Ok(definition) => match descriptor_methods(&definition) {
            Ok(methods) => quote! {
            pub fn layout() -> std::rc::Rc<rils_value::DynamicLayout> {
                rils_value::DynamicLayout::of::<rils_stdlib::stdlib::string::String>(
                    crate::Type::String,
                )
            }

            pub fn descriptor() -> std::rc::Rc<crate::value::NativeType> {
                type NativeString = rils_stdlib::stdlib::string::String;
                std::thread_local! {
                    static DESCRIPTOR: std::rc::Rc<crate::value::NativeType> = std::rc::Rc::new(
                        crate::value::NativeType::new::<NativeString>(crate::Type::String)
                            .register_method(crate::value::native_ops::CLONE, |context| {
                                let clone = context.receiver::<NativeString, _>(Clone::clone)?;
                                Ok(crate::Value::Native(context.new_object(clone)?))
                            })
                            .register_method(crate::value::native_ops::EQUAL, |context| {
                                let [crate::Value::Native(other)] = context.arguments() else {
                                    return Err("string equality expects one native string".into());
                                };
                                let equal = context.receiver::<NativeString, _>(|value| {
                                    other.with::<NativeString, _>(|other| value == other)
                                })??;
                                Ok(crate::Value::from(crate::value::native_bool(equal)))
                            })
                            #(#methods)*
                    );
                }
                DESCRIPTOR.with(std::rc::Rc::clone)
            }
        }
            .into(),
            Err(error) => error.into_compile_error().into(),
        },
        Err(error) => error.into_compile_error().into(),
    }
}

fn descriptor_methods(definition: &Definition) -> syn::Result<Vec<proc_macro2::TokenStream>> {
    definition
        .methods()
        .filter(|method| {
            method.item.sig.receiver().is_some()
                && !method.requires_owned_frame()
                && !method
                    .item
                    .attrs
                    .iter()
                    .any(|attr| attr.path().is_ident("rils_context"))
        })
        .map(|method| {
        let name = &method.item.sig.ident;
        let symbol = method.symbol();
        let arity = method.item.sig.inputs.len() - 1;
        if let Some(input) = method.item.sig.inputs.iter().nth(1) {
            return Err(Error::new_spanned(input, "unsupported borrowed string argument"));
        }
        let call = method.invoke(Some(quote!(receiver)), []);
        Ok(quote! {
            .register_method(#symbol, |context| {
                let arguments = context.arguments();
                if arguments.len() != #arity {
                    return Err(format!("{} expects {} arguments, found {}", stringify!(#name), #arity, arguments.len()));
                }
                let result = context.receiver::<NativeString, _>(|receiver| {
                    #call
                })?;
                crate::runtime_builtins::output::value(result)
            })
        })
    }).collect()
}

pub(super) fn expand_source(path: Path, module: ItemMod) -> TokenStream {
    match Definition::parse(path, module) {
        Ok(definition) => {
            let source = definition.source();
            quote!(#source).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}

pub(super) fn expand_trait_impls(path: Path, module: ItemMod) -> TokenStream {
    match Definition::parse(path, module) {
        Ok(definition) => {
            let implementations =
                super::trait_impls::tokens("string", &definition.traits, &definition.trait_impls);
            quote!(pub const TRAIT_IMPLS: &[crate::BuiltinTraitImpl] = #implementations;).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}

pub(super) fn expand_metadata(path: Path, module: ItemMod) -> TokenStream {
    let definition = match Definition::parse(path, module) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    let documentation = super::documentation(&definition.item.attrs);
    let layout = match super::structure::layout_contract::tokens(&definition.item) {
        Ok(layout) => layout,
        Err(error) => return error.into_compile_error().into(),
    };
    let implementations =
        super::trait_impls::tokens("string", &definition.traits, &definition.trait_impls);
    let methods = definition.methods().map(|method| {
        let name = method.item.sig.ident.to_string();
        let id_path = method.symbol();
        let trait_name = match method.trait_name() {
            Some(name) => quote!(Some(#name)),
            None => quote!(None),
        };
        let has_context = method.context_handler()?.is_some();
        let owned = method.requires_owned_frame() || has_context;
        let (kind, receiver, start) = if let Some(receiver) = method.item.sig.receiver() {
            if receiver.reference.is_none() {
                (quote!(crate::BuiltinMemberKind::Method), quote!(Some(crate::ReceiverMode::Owned)), 1)
            } else if receiver.mutability.is_some() {
                (quote!(crate::BuiltinMemberKind::Method), quote!(Some(crate::ReceiverMode::Mutable)), 1)
            } else {
                (quote!(crate::BuiltinMemberKind::Method), quote!(Some(crate::ReceiverMode::Shared)), 1)
            }
        } else {
            (quote!(crate::BuiltinMemberKind::AssociatedFunction), quote!(None), 0)
        };
        let borrows_from_receiver_only = method
            .item
            .attrs
            .iter()
            .any(|attr| attr.path().is_ident("rils_receiver_only_borrow"));
        let docs = super::documentation(&method.item.attrs);
        let names = super::parameter_names(&method.item.sig);
        let parameters = method.item.sig.inputs.iter().skip(start).map(|input| {
            let FnArg::Typed(parameter) = input else { return Err(Error::new_spanned(input, "unexpected receiver")); };
            type_patterns::tokens(&parameter.ty)
        }).collect::<syn::Result<Vec<_>>>()?;
        let result = if let Some(attr) = method
            .item
            .attrs
            .iter()
            .find(|attr| attr.path().is_ident("rils_return"))
        {
            let ty: syn::Type = attr.parse_args()?;
            type_patterns::tokens(&ty)?
        } else {
            match &method.item.sig.output {
                ReturnType::Default => quote!(TypePattern::Unit),
                ReturnType::Type(_, ty) => type_patterns::tokens(ty)?,
            }
        };
        Ok(quote! {
            crate::BuiltinMember {
                name: #name,
                trait_name: #trait_name,
                kind: #kind,
                signature: Some(crate::BuiltinSignature { parameter_names: &[#(#names),*], parameter_capabilities: &[], parameters: &[#(#parameters),*], result: #result, variadic: false }),
                value_type: None,
                receiver: #receiver,
                native_symbol: Some(#id_path),
                native_bridge: #owned,
                required: true,
                borrows_from_receiver_only: #borrows_from_receiver_only,
                type_parameters: &[],
                documentation: #docs,
            }
        })
    }).collect::<syn::Result<Vec<_>>>();
    match methods {
        Ok(methods) => quote! {
            use crate::TypePattern;
            pub const DECLARATION: crate::BuiltinDeclaration = crate::BuiltinDeclaration {
            structural_sequence: None,
                path: "string",
                kind: crate::BuiltinKind::Primitive,
                opaque_native: false,
                fundamental: false,
                layout: Some(#layout),
            native_instances: &[],
            entry: None,
            syntax_constructors: &[],
                source: None,
                supertraits: &[],
                trait_impls: #implementations,
                type_parameters: &[],
                members: &[#(#methods),*],
                signature: None,
                native_symbol: None,
                backend: crate::BuiltinBackend::Runtime,
                documentation: #documentation,
            };
        }
        .into(),
        Err(error) => error.into_compile_error().into(),
    }
}

pub(super) fn expand_native(path: Path, module: ItemMod) -> TokenStream {
    native_tokens(path, module)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

pub(super) fn native_tokens(path: Path, module: ItemMod) -> syn::Result<proc_macro2::TokenStream> {
    let definition = Definition::parse(path, module)?;
    let owned = owned::tokens(&definition)?;
    let mut context_entries = Vec::new();
    let mut context_owned_entries = Vec::new();
    let mut borrowed_entries = Vec::new();
    for method in definition.methods() {
        let id_path = method.symbol();
        let arity = method.item.sig.inputs.len();
        if let Some(handler) = method.context_handler()? {
            let owned_receiver = method
                .item
                .sig
                .receiver()
                .is_some_and(|receiver| receiver.reference.is_none());
            let body = quote! {
                if arguments.len() == #arity {
                    #handler(context, arguments)
                } else {
                    Err(format!("native method `{}` expects {} arguments, found {}", #id_path, #arity, arguments.len()).into())
                }
            };
            if owned_receiver {
                context_owned_entries.push((id_path, body));
            } else {
                context_entries.push((id_path, body));
            }
            continue;
        }
        if method.requires_owned_frame() {
            continue;
        }
        let name = &method.item.sig.ident;
        let shared = method.item.sig.receiver().is_some();
        if let Some(input) = method.item.sig.inputs.iter().nth(usize::from(shared)) {
            return Err(Error::new_spanned(
                input,
                "unsupported borrowed string argument",
            ));
        }
        let call = method.invoke(shared.then(|| quote!(receiver)), []);
        let output = quote!(crate::runtime_builtins::output::value(#call));
        let call = if shared {
            quote! {
                crate::host_value::with_rust_value::<rils_stdlib::stdlib::string::String, _>(
                    &arguments[0], |receiver| { #output },
                )?
            }
        } else {
            output
        };
        borrowed_entries.push((id_path.clone(), quote!((|| -> Result<crate::Value, String> {
                if arguments.len() != #arity {
                    return Err(format!("{} expects {} arguments, found {}", stringify!(#name), #arity, arguments.len()));
                }
                #call
            })())));
    }
    let borrowed = if borrowed_entries.is_empty() {
        proc_macro2::TokenStream::new()
    } else {
        Table::Borrowed.emit(borrowed_entries)
    };
    let context = if context_entries.is_empty() {
        proc_macro2::TokenStream::new()
    } else {
        Table::Context.emit(context_entries)
    };
    let context_owned = if context_owned_entries.is_empty() {
        proc_macro2::TokenStream::new()
    } else {
        Table::ContextOwned.emit(context_owned_entries)
    };
    Ok(quote! { #owned #borrowed #context #context_owned })
}
