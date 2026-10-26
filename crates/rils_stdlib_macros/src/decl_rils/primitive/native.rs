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
    let constant_name = format_ident!("constant_{}", primitive);
    let numeric_module = if float { format_ident!("float") } else { format_ident!("integer") };
    let rust_type = quote!(rils_stdlib::stdlib::#numeric_module::Number<#primitive>);
    let rust_path = quote!(rils_stdlib::stdlib::#numeric_module::Number::<#primitive>);
    let methods = definition.methods.iter()
        .filter(|method| !method.attrs.iter().any(|attr| attr.path().is_ident("constant")))
        .map(|method| {
            let name = &method.sig.ident;
            let id_path = format!("{}::{name}", if float { "core::float" } else { "core::integer" });
            let receiver = method.sig.receiver();
            if receiver.is_some_and(|receiver| receiver.reference.is_some()) {
                return Err(Error::new_spanned(method, "primitive native bridge requires an owned receiver"));
            }
            let arity = method.sig.inputs.len();
            let receiver_input = receiver.map(|_| quote! {
                let native_self: #rust_type = super::NativeInput::from_value(&arguments[0])?;
            });
            let mut argument_inputs = Vec::new();
            let mut argument_names = Vec::new();
            for (index, input) in method.sig.inputs.iter().enumerate().skip(usize::from(receiver.is_some())) {
                let FnArg::Typed(parameter) = input else { return Err(Error::new_spanned(input, "unexpected receiver")); };
                let ty = match parameter.ty.as_ref() {
                    Type::Path(path) if path.path.is_ident("Self") => rust_type.clone(),
                    Type::Path(path) if path.path.is_ident("u32") => quote!(u32),
                    Type::Path(path) if path.path.is_ident("Integer") => quote!(rils_stdlib::stdlib::integer::Integer),
                    _ => return Err(Error::new_spanned(&parameter.ty, "unsupported primitive argument")),
                };
                let argument = format_ident!("arg_{index}");
                argument_inputs.push(quote! {
                    let #argument: #ty = super::NativeInput::from_value(&arguments[#index])?;
                });
                argument_names.push(argument);
            }
            let preflight = match name.to_string().as_str() {
                "clamp" if float => quote! {
                    if arg_1.0.is_nan() || arg_2.0.is_nan() || arg_1.0 > arg_2.0 {
                        return Err("float clamp requires non-NaN bounds with min <= max".into());
                    }
                },
                "pow" if !float => quote! {
                    if native_self.0.checked_pow(arg_1).is_none() { return Err("integer overflow".into()); }
                },
                "abs" if primitive.to_string().starts_with('i') => quote! {
                    if native_self.0.checked_abs().is_none() { return Err("integer overflow".into()); }
                },
                "div_euclid" if !float => quote! {
                    if arg_1.0 == 0 { return Err("division by zero".into()); }
                    if native_self.0.checked_div_euclid(arg_1.0).is_none() { return Err("integer overflow".into()); }
                },
                "rem_euclid" if !float => quote! {
                    if arg_1.0 == 0 { return Err("division by zero".into()); }
                    if native_self.0.checked_rem_euclid(arg_1.0).is_none() { return Err("integer overflow".into()); }
                },
                _ => quote!(),
            };
            let call = if receiver.is_some() {
                quote!(native_self.#name(#(#argument_names),*))
            } else {
                quote!(#rust_path::#name(#(#argument_names),*))
            };
            Ok(quote! {
                #id_path => Some((|| -> Result<crate::Value, String> {
                    if arguments.len() != #arity {
                        return Err(format!("{} expects {} arguments, found {}", stringify!(#name), #arity, arguments.len()));
                    }
                    #receiver_input
                    #(#argument_inputs)*
                    #preflight
                    super::NativeOutput::into_value(#call)
                })())
            })
        }).collect::<syn::Result<Vec<_>>>();
    let constants = definition
        .methods
        .iter()
        .filter(|method| {
            method
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("constant"))
        })
        .map(|method| {
            let name = &method.sig.ident;
            let variant = match name.to_string().as_str() {
                "MIN" => format_ident!("Min"),
                "MAX" => format_ident!("Max"),
                "BITS" if !float => format_ident!("Bits"),
                "EPSILON" if float => format_ident!("Epsilon"),
                "MIN_POSITIVE" if float => format_ident!("MinPositive"),
                "NAN" if float => format_ident!("Nan"),
                "INFINITY" if float => format_ident!("Infinity"),
                "NEG_INFINITY" if float => format_ident!("NegInfinity"),
                _ => return Err(Error::new_spanned(method, "unsupported numeric constant")),
            };
            let id_type = if float { quote!(rils_builtins::FloatConstantId) } else { quote!(rils_builtins::IntegerConstantId) };
            let id = quote!(#id_type::#variant);
            Ok(quote!(#id => Some(super::NativeOutput::into_value(#rust_path::#name())),))
        })
        .collect::<syn::Result<Vec<_>>>();
    let constant_id_type = if float { quote!(rils_builtins::FloatConstantId) } else { quote!(rils_builtins::IntegerConstantId) };
    match (methods, constants) {
        (Ok(methods), Ok(constants)) => Ok(quote! {
            fn #call_name(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
                match symbol { #(#methods,)* _ => None }
            }
            fn #constant_name(id: #constant_id_type) -> Option<Result<crate::Value, String>> {
                match id { #(#constants)* }
            }
        }),
        (Err(error), _) | (_, Err(error)) => Err(error),
    }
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
        let copy = if definition.traits.iter().any(|path| path.is_ident("Copy")) {
            quote!(.with_copy::<#rust_type>())
        } else {
            quote!()
        };
        let methods = definition.methods.iter()
            .filter(|method| method.sig.receiver().is_some()
                && !method.attrs.iter().any(|attr| attr.path().is_ident("constant")))
            .map(|method| {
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
                        Type::Path(path) if path.path.is_ident("u32") => quote!(u32),
                        Type::Path(path) if path.path.is_ident("Integer") => quote!(rils_stdlib::stdlib::integer::Integer),
                        _ => return Err(Error::new_spanned(&parameter.ty, "unsupported primitive argument")),
                    };
                    let name = format_ident!("arg_{}", index - 1);
                    let argument_index = index - 1;
                    inputs.push(quote! {
                        let #name: #ty = super::NativeInput::from_value(&context.arguments()[#argument_index])?;
                    });
                    names.push(name);
                }
                let arity = names.len();
                let preflight = match method_name.to_string().as_str() {
                    "clamp" if float => quote! {
                        if arg_0.0.is_nan() || arg_1.0.is_nan() || arg_0.0 > arg_1.0 {
                            return Err("float clamp requires non-NaN bounds with min <= max".into());
                        }
                    },
                    "pow" if !float => quote! {
                        if receiver.0.checked_pow(arg_0).is_none() { return Err("integer overflow".into()); }
                    },
                    "abs" if primitive.to_string().starts_with('i') => quote! {
                        if receiver.0.checked_abs().is_none() { return Err("integer overflow".into()); }
                    },
                    "div_euclid" if !float => quote! {
                        if arg_0.0 == 0 { return Err("division by zero".into()); }
                        if receiver.0.checked_div_euclid(arg_0.0).is_none() { return Err("integer overflow".into()); }
                    },
                    "rem_euclid" if !float => quote! {
                        if arg_0.0 == 0 { return Err("division by zero".into()); }
                        if receiver.0.checked_rem_euclid(arg_0.0).is_none() { return Err("integer overflow".into()); }
                    },
                    _ => quote!(),
                };
                Ok(quote! {
                    .register_method(#symbol, |context| {
                        if context.arguments().len() != #arity {
                            return Err(format!("{} expects {} arguments, found {}", stringify!(#method_name), #arity, context.arguments().len()));
                        }
                        let receiver = context.receiver::<#rust_type, _>(|value| *value)?;
                        #(#inputs)*
                        #preflight
                        super::NativeOutput::into_value(receiver.#method_name(#(#names),*))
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
    let target_dispatch = mappings.iter().map(|mapping| {
        let wrapper = mapping.variant();
        let call_name = format_ident!("call_{}", mapping.primitive);
        quote!(Some(rils_builtins::IntegerType::#wrapper) => #call_name(symbol, arguments),)
    });
    let constant_dispatch = mappings.iter().map(|mapping| {
        let wrapper = mapping.variant();
        let constant_name = format_ident!("constant_{}", mapping.primitive);
        let target_type = if float {
            quote!(crate::FloatType)
        } else {
            quote!(rils_builtins::IntegerType)
        };
        quote!(#target_type::#wrapper => #constant_name(id),)
    });
    let arithmetic = arithmetic::dispatch(&definition);
    if float {
        return quote! {
            #(#bindings)*
            #(#descriptors)*
            #arithmetic
            pub fn call(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
                match arguments.first().and_then(crate::runtime_type::receiver_type) { #(#receiver_dispatch)* _ => None }
            }
            pub fn constant(target: crate::FloatType, id: rils_builtins::FloatConstantId) -> Option<Result<crate::Value, String>> {
                match target { #(#constant_dispatch)* }
            }
        }.into();
    }
    quote! {
        #(#bindings)*
        #(#descriptors)*
        #arithmetic
        pub fn call(
            symbol: &str,
            target: Option<rils_builtins::IntegerType>,
            arguments: &[crate::Value],
        ) -> Option<Result<crate::Value, String>> {
            if symbol == "core::integer::try_from" {
                match target { #(#target_dispatch)* _ => None }
            } else {
                match arguments.first().and_then(crate::runtime_type::receiver_type) { #(#receiver_dispatch)* _ => None }
            }
        }
        pub fn constant(
            target: rils_builtins::IntegerType,
            id: rils_builtins::IntegerConstantId,
        ) -> Option<Result<crate::Value, String>> {
            match target { #(#constant_dispatch)* }
        }
    }
    .into()
}
