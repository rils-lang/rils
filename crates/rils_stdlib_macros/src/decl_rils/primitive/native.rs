//! Existing intrinsic calls and native descriptors for numeric families.

use super::{Definition, arithmetic, storage};
use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{Error, FnArg, ItemMod, Path, Type};

pub(super) fn expand_native(path: Path, module: ItemMod) -> TokenStream {
    let definition = match Definition::parse(path, module) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    let float = definition.float;
    let mappings = definition.family.iter().collect::<Vec<_>>();
    let bindings = mappings.iter().map(|mapping| {
    let primitive = &mapping.primitive;
    let call_name = format_ident!("call_{}", primitive);
    let numeric_module = if float { format_ident!("float") } else { format_ident!("integer") };
    let rust_type = quote!(rils_stdlib::stdlib::#numeric_module::Number<#primitive>);
    let rust_path = quote!(rils_stdlib::stdlib::#numeric_module::Number::<#primitive>);
    let methods = definition.methods.iter()
        .filter(|entry| !entry.is_instance_specific()
            && !entry.method.attrs.iter().any(|attr| attr.path().is_ident("constant")))
        .map(|entry| {
            let method = &entry.method;
            let name = &method.sig.ident;
            let id_path = format!("{}::{name}", if float { "core::float" } else { "core::integer" });
            let receiver = method.sig.receiver();
            if receiver.is_some_and(|receiver| receiver.reference.is_some()) {
                return Err(Error::new_spanned(method, "primitive native bridge requires an owned receiver"));
            }
            let arity = method.sig.inputs.len();
            let receiver_input = receiver.map(|_| quote! {
                let native_self: #rust_type = crate::runtime_builtins::input::copy(&arguments[0])?;
            });
            let mut argument_inputs = Vec::new();
            let mut argument_names = Vec::new();
            for (index, input) in method.sig.inputs.iter().enumerate().skip(usize::from(receiver.is_some())) {
                let FnArg::Typed(parameter) = input else { return Err(Error::new_spanned(input, "unexpected receiver")); };
                let ty = match parameter.ty.as_ref() {
                    Type::Path(path) if path.path.is_ident("Self") => rust_type.clone(),
                    Type::Path(path) if path.path.is_ident("i32") => quote!(i32),
                    Type::Path(path) if path.path.is_ident("u32") => quote!(u32),
                    Type::Path(path) if path.path.is_ident("u64") => quote!(u64),
                    Type::Path(path) if path.path.is_ident("f32") => quote!(f32),
                    Type::Path(path) if path.path.is_ident("f64") => quote!(f64),
                    Type::Path(path) if path.path.is_ident("Integer") => quote!(rils_stdlib::stdlib::integer::Integer),
                    _ => return Err(Error::new_spanned(&parameter.ty, "unsupported primitive argument")),
                };
                let argument = format_ident!("arg_{index}");
                argument_inputs.push(quote! {
                    let #argument: #ty = crate::runtime_builtins::input::copy(&arguments[#index])?;
                });
                argument_names.push(argument);
            }
            let fallible = super::super::sum::fallible::method(method);
            let call_name = fallible.as_ref().map_or(name, |method| &method.sig.ident);
            let propagate = fallible.is_some().then(|| quote!(?));
            let call = if receiver.is_some() {
                quote!(native_self.#call_name(#(#argument_names),*)#propagate)
            } else {
                quote!(#rust_path::#call_name(#(#argument_names),*)#propagate)
            };
            let body_name = format_ident!("{}_{}", primitive, name);
            let body = quote! {
                fn #body_name(arguments: &[crate::Value]) -> Result<crate::Value, String> {
                    if arguments.len() != #arity {
                        return Err(format!("{} expects {} arguments, found {}", stringify!(#name), #arity, arguments.len()));
                    }
                    #receiver_input
                    #(#argument_inputs)*
                    crate::runtime_builtins::output::value(#call)
                }
            };
            Ok((body, quote!(#id_path => Some(#body_name(arguments)),)))
        }).collect::<syn::Result<Vec<_>>>();
    methods.map(|methods| {
        let (bodies, calls): (Vec<_>, Vec<_>) = methods.into_iter().unzip();
        quote! {
            #(#bodies)*
            fn #call_name(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
                match symbol { #(#calls)* _ => None }
            }
        }
    })
    }).collect::<syn::Result<Vec<_>>>();
    let bindings = match bindings {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    let descriptors = mappings.iter().map(|mapping| {
        let primitive = &mapping.primitive;
        let variant = mapping.variant();
        let name = format_ident!("descriptor_{}", primitive);
        let numeric_module = if float { format_ident!("float") } else { format_ident!("integer") };
        let rust_type = quote!(rils_stdlib::stdlib::#numeric_module::Number<#primitive>);
        let storage_bridge = storage::execution_bridge(primitive, &numeric_module);
        let type_token = if float {
            quote!(crate::Type::Float(crate::FloatType::#variant))
        } else {
            quote!(crate::Type::Integer(crate::IntegerType::#variant))
        };
        let copy = if definition.traits_for(mapping).iter().any(|path| path.is_ident("Copy")) {
            quote!(.with_copy::<#rust_type>())
        } else {
            quote!()
        };
        let methods = definition.methods.iter()
            .filter(|entry| !entry.is_instance_specific()
                && entry.method.sig.receiver().is_some()
                && !entry.method.attrs.iter().any(|attr| attr.path().is_ident("constant")))
            .map(|entry| {
                let method = &entry.method;
                let method_name = &method.sig.ident;
                let symbol = format!("{}::{method_name}", if float { "core::float" } else { "core::integer" });
                let mut inputs = Vec::new();
                let mut names = Vec::new();
                for (index, input) in method.sig.inputs.iter().enumerate().skip(1) {
                    let FnArg::Typed(parameter) = input else {
                        return Err(Error::new_spanned(input, "unexpected receiver"));
                    };
                    let ty = match parameter.ty.as_ref() {
                        Type::Path(path) if path.path.is_ident("Self") => rust_type.clone(),
                        Type::Path(path) if path.path.is_ident("i32") => quote!(i32),
                        Type::Path(path) if path.path.is_ident("u32") => quote!(u32),
                        Type::Path(path) if path.path.is_ident("u64") => quote!(u64),
                        Type::Path(path) if path.path.is_ident("f32") => quote!(f32),
                        Type::Path(path) if path.path.is_ident("f64") => quote!(f64),
                        Type::Path(path) if path.path.is_ident("Integer") => quote!(rils_stdlib::stdlib::integer::Integer),
                        _ => return Err(Error::new_spanned(&parameter.ty, "unsupported primitive argument")),
                    };
                    let name = format_ident!("arg_{}", index - 1);
                    let argument_index = index - 1;
                    inputs.push(quote! {
                        let #name: #ty = crate::runtime_builtins::input::copy(&context.arguments()[#argument_index])?;
                    });
                    names.push(name);
                }
                let arity = names.len();
                let fallible = super::super::sum::fallible::method(method);
                let call_name = fallible.as_ref().map_or(method_name, |method| &method.sig.ident);
                let propagate = fallible.is_some().then(|| quote!(?));
                Ok(quote! {
                    .register_method(#symbol, |context| {
                        if context.arguments().len() != #arity {
                            return Err(format!("{} expects {} arguments, found {}", stringify!(#method_name), #arity, context.arguments().len()));
                        }
                        let receiver = context.receiver::<#rust_type, _>(|value| *value)?;
                        #(#inputs)*
                        crate::runtime_builtins::output::value(receiver.#call_name(#(#names),*)#propagate)
                    })
                })
            })
            .collect::<syn::Result<Vec<_>>>();
        let methods = match methods {
            Ok(methods) => methods,
            Err(error) => return error.into_compile_error(),
        };
        quote! {
            #storage_bridge
            pub fn #name() -> std::rc::Rc<crate::value::NativeType> {
                std::thread_local! {
                    static DESCRIPTOR: std::rc::Rc<crate::value::NativeType> = std::rc::Rc::new(
                        crate::value::NativeType::new::<#rust_type>(#type_token)
                            #copy
                            .register_method(crate::value::native_ops::EQUAL, |context| {
                                let [crate::Value::Native(other)] = context.arguments() else {
                                    return Err("numeric equality expects a native argument".into());
                                };
                                Ok(crate::Value::from(crate::value::native_bool(context.receiver::<#rust_type, _>(|left| {
                                    other.with::<#rust_type, _>(|right| left.0 == right.0)
                                })??)))
                            })
                            #(#methods)*
                    );
                }
                DESCRIPTOR.with(std::rc::Rc::clone)
            }
        }
    });
    let receiver_dispatch = mappings.iter().map(|mapping| {
        let wrapper = mapping.variant();
        let call_name = format_ident!("call_{}", mapping.primitive);
        let receiver_type = if float {
            quote!(crate::Type::Float(crate::FloatType::#wrapper))
        } else {
            quote!(crate::Type::Integer(crate::IntegerType::#wrapper))
        };
        quote!(Some(#receiver_type) => #call_name(symbol, arguments),)
    });
    let associated_dispatch = definition.methods.iter()
        .filter(|entry| !entry.is_instance_specific()
            && entry.method.sig.receiver().is_none()
            && !entry.method.attrs.iter().any(|attr| attr.path().is_ident("constant")))
        .map(|entry| {
            let method = &entry.method;
            let name = &method.sig.ident;
            let symbol = format!("core::integer::{name}");
            let target_dispatch = mappings.iter().map(|mapping| {
                let wrapper = mapping.variant();
                let call_name = format_ident!("call_{}", mapping.primitive);
                quote!(Some(rils_builtins::IntegerType::#wrapper) => #call_name(symbol, arguments),)
            });
            quote! {
                #symbol => {
                    if target.is_none() {
                        return Some(Err(concat!("integer ", stringify!(#name), " is missing its target type").into()));
                    }
                    match target { #(#target_dispatch)* _ => None }
                },
            }
        });
    let linked = linked_methods(&definition);
    let arithmetic = arithmetic::dispatch(&definition);
    if float {
        return quote! {
            #(#bindings)*
            #(#descriptors)*
            #arithmetic
            #linked
            pub fn call(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
                match arguments.first().and_then(crate::runtime_type::receiver_type) { #(#receiver_dispatch)* _ => None }
            }

        }.into();
    }
    quote! {
        #(#bindings)*
        #(#descriptors)*
        #arithmetic
            #linked
        pub fn call(
            symbol: &str,
            target: Option<rils_builtins::IntegerType>,
            arguments: &[crate::Value],
        ) -> Option<Result<crate::Value, String>> {
            match symbol {
                #(#associated_dispatch)*
                _ => match arguments.first().and_then(crate::runtime_type::receiver_type) { #(#receiver_dispatch)* _ => None },
            }
        }

    }
    .into()
}

/// Numeric method imports erase the receiver width. Bind the operation once,
/// then select its concrete implementation from the live receiver.
fn linked_methods(definition: &Definition) -> proc_macro2::TokenStream {
    let family = if definition.float { "float" } else { "integer" };
    let methods = definition.methods.iter()
        .filter(|entry| !entry.is_instance_specific()
            && !entry.method.attrs.iter().any(|attr| attr.path().is_ident("constant")))
        .map(|entry| {
            let method = &entry.method;
            let name = &method.sig.ident;
        let symbol = format!("core::{family}::{name}");
        if method.sig.receiver().is_none() {
            let cases = definition.family.iter().map(|mapping| {
                let variant = mapping.variant();
                let body = format_ident!("{}_{}", mapping.primitive, name);
                quote!(Some(rils_builtins::IntegerType::#variant) => Some(#body),)
            });
            return quote!(#symbol => match target { #(#cases)* _ => Some(|_| Err(concat!("integer ", stringify!(#name), " is missing its target type").into())) },);
        }
        let cases = definition.family.iter().map(|mapping| {
            let variant = mapping.variant();
            let body = format_ident!("{}_{}", mapping.primitive, name);
            let ty = if definition.float { quote!(crate::Type::Float(crate::FloatType::#variant)) } else { quote!(crate::Type::Integer(crate::IntegerType::#variant)) };
            quote!(Some(#ty) => #body(arguments),)
        });
        let bad_receiver = if definition.float {
            quote!(Err(match arguments.first() { Some(value) => format!("float intrinsic expects a float receiver, found {}", value.type_name()), None => "float intrinsic is missing its receiver".into() }))
        } else {
            quote!(Err("unknown integer intrinsic or receiver type".into()))
        };
        quote!(#symbol => Some(|arguments| match arguments.first().and_then(crate::runtime_type::receiver_type) { #(#cases)* _ => #bad_receiver }),)
    });
    let target = if definition.float {
        quote!()
    } else {
        quote!(, target: Option<rils_builtins::IntegerType>)
    };
    quote! {
        pub fn link(symbol: &str #target) -> Option<fn(&[crate::Value]) -> Result<crate::Value, String>> {
            match symbol { #(#methods)* _ => None }
        }
    }
}
