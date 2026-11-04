//! Native declaration support for the built-in `string` primitive.

use proc_macro::TokenStream;
use quote::{ToTokens, quote};
use syn::{Error, FnArg, ItemMod, Path, ReturnType, Type};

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
            impl crate::runtime_builtins::native_output::NativeOutput for rils_stdlib::stdlib::string::String {
                fn output_type() -> crate::Type { crate::Type::String }
                fn into_value(self) -> Result<crate::Value, String> {
                    Ok(crate::Value::Native(crate::value::NativeObject::new(descriptor(), self)?))
                }
            }
            impl crate::runtime_builtins::native_output::NativeOutput for std::string::String {
                fn output_type() -> crate::Type { crate::Type::String }
                fn into_value(self) -> Result<crate::Value, String> {
                    crate::runtime_builtins::native_output::NativeOutput::into_value(rils_stdlib::stdlib::string::String::from(self))
                }
            }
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
    definition.methods().filter(|method| method.item.sig.receiver().is_some() && !method.owned()).map(|method| {
        let name = &method.item.sig.ident;
        let symbol = method.symbol();
        let arity = method.item.sig.inputs.len() - 1;
        let converted = method.item.sig.inputs.iter().enumerate().skip(1).map(|(index, input)| {
            let FnArg::Typed(parameter) = input else {
                return Err(Error::new_spanned(input, "unexpected receiver"));
            };
            let index = index - 1;
            let binding = quote::format_ident!("argument_{index}");
            match parameter.ty.as_ref() {
                Type::Path(path) if path.path.is_ident("String") || path.path.is_ident("Self") => {
                    Ok((binding, quote!(crate::host_value::with_rust_value::<rils_stdlib::stdlib::string::String, _>(&arguments[#index], Clone::clone)?)))
                }
                Type::Path(path) if path.path.is_ident("usize") => {
                    Ok((binding, quote!(arguments[#index].get_cloned::<usize>()?)))
                }
                _ => Err(Error::new_spanned(&parameter.ty, "unsupported string argument")),
            }
        }).collect::<syn::Result<Vec<_>>>()?;
        let bindings = converted.iter().map(|(binding, _)| binding);
        let expressions = converted.iter().map(|(_, expression)| expression);
        let call = method.invoke(Some(quote!(receiver)), converted.iter().map(|(binding, _)| quote!(#binding)));
        Ok(quote! {
            .register_method(#symbol, |context| {
                let arguments = context.arguments();
                if arguments.len() != #arity {
                    return Err(format!("{} expects {} arguments, found {}", stringify!(#name), #arity, arguments.len()));
                }
                #(let #bindings = #expressions;)*
                let result = context.receiver::<NativeString, _>(|receiver| {
                    #call
                })?;
                crate::runtime_builtins::native_output::NativeOutput::into_value(result)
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
        let owned = method.owned();
        let (kind, receiver, start) = if owned {
            (quote!(crate::BuiltinMemberKind::Method), quote!(Some(crate::ReceiverMode::Owned)), 1)
        } else if method.item.sig.receiver().is_some() {
            (quote!(crate::BuiltinMemberKind::Method), quote!(Some(crate::ReceiverMode::Shared)), 1)
        } else {
            (quote!(crate::BuiltinMemberKind::AssociatedFunction), quote!(None), 0)
        };
        let docs = super::documentation(&method.item.attrs);
        let parameters = method.item.sig.inputs.iter().skip(start).map(|input| {
            let FnArg::Typed(parameter) = input else { return Err(Error::new_spanned(input, "unexpected receiver")); };
            type_patterns::tokens(&parameter.ty)
        }).collect::<syn::Result<Vec<_>>>()?;
        let result = match &method.item.sig.output {
            ReturnType::Default => quote!(TypePattern::Unit),
            ReturnType::Type(_, ty) => type_patterns::tokens(ty)?,
        };
        Ok(quote! {
            crate::BuiltinMember {
                name: #name,
                trait_name: #trait_name,
                kind: #kind,
                signature: Some(crate::BuiltinSignature { parameters: &[#(#parameters),*], result: #result, variadic: false }),
                value_type: None,
                receiver: #receiver,
                native_symbol: Some(#id_path),
                native_bridge: #owned,
                required: true,
                type_parameters: &[],
                documentation: #docs,
            }
        })
    }).collect::<syn::Result<Vec<_>>>();
    match methods {
        Ok(methods) => quote! {
            use crate::TypePattern;
            pub const DECLARATION: crate::BuiltinDeclaration = crate::BuiltinDeclaration {
                path: "string",
                kind: crate::BuiltinKind::Primitive,
                opaque_native: false,
                layout: Some(#layout),
            native_instances: &[],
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
    let methods = definition.methods().filter(|method| !method.owned()).map(|method| {
        let name = &method.item.sig.ident;
        let id_path = method.symbol();
        let arity = method.item.sig.inputs.len();
        let shared = method.item.sig.receiver().is_some();
        let arguments = method.item.sig.inputs.iter().enumerate().skip(usize::from(shared)).map(|(index, input)| {
            let FnArg::Typed(parameter) = input else { return Err(Error::new_spanned(input, "unexpected receiver")); };
            let value = match parameter.ty.as_ref() {
                Type::Path(path) if path.path.is_ident("String") || path.path.is_ident("Self") => quote!(crate::host_value::with_rust_value::<rils_stdlib::stdlib::string::String, _>(&arguments[#index], Clone::clone)?),
                Type::Path(path) if path.path.is_ident("usize") => quote!(arguments[#index].get_cloned::<usize>()?),
                _ => return Err(Error::new_spanned(&parameter.ty, "unsupported string argument")),
            };
            Ok(value)
        }).collect::<syn::Result<Vec<_>>>()?;
        let call = method.invoke(shared.then(|| quote!(receiver)), arguments);
        let output = quote!(crate::runtime_builtins::native_output::NativeOutput::into_value(#call));
        let call = if shared {
            quote! {
                crate::host_value::with_rust_value::<rils_stdlib::stdlib::string::String, _>(
                    &arguments[0], |receiver| { #output },
                )?
            }
        } else {
            output
        };
        Ok(quote! {
            #id_path => Some((|| -> Result<crate::Value, String> {
                if arguments.len() != #arity {
                    return Err(format!("{} expects {} arguments, found {}", stringify!(#name), #arity, arguments.len()));
                }
                #call
            })()),
        })
    }).collect::<syn::Result<Vec<_>>>()?;
    Ok(quote! {
            #owned
            pub fn call_symbol(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
                match symbol { #(#methods)* _ => None }
            }
    })
}
