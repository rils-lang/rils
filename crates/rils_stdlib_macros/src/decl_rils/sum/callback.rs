//! Generic callback signatures use the same declaration-bound conversion plans.
use quote::{format_ident, quote};
use syn::{FnArg, ImplItemFn, ItemEnum, ReturnType, Type};

use super::super::{Definition, Tokens};

pub(super) fn supports(item: &ItemEnum, method: &ImplItemFn) -> bool {
    if !method
        .sig
        .receiver()
        .is_some_and(|receiver| receiver.reference.is_none())
    {
        return false;
    }
    let generics = item
        .generics
        .type_params()
        .chain(method.sig.generics.type_params())
        .map(|parameter| parameter.ident.to_string())
        .collect::<Vec<_>>();
    let mut found = false;
    for argument in method.sig.inputs.iter().skip(1) {
        let FnArg::Typed(argument) = argument else {
            return false;
        };
        if let Type::BareFn(callback) = argument.ty.as_ref() {
            found = true;
            if matches!(&callback.output, ReturnType::Type(_, ty) if matches!(ty.as_ref(), Type::Reference(_)))
            {
                return false;
            }
            for input in &callback.inputs {
                if let Type::Reference(reference) = &input.ty
                    && (reference.mutability.is_some()
                        || !matches!(reference.elem.as_ref(), Type::Path(path) if generics.iter().any(|name| path.path.is_ident(name))))
                {
                    return false;
                }
            }
        } else if matches!(argument.ty.as_ref(), Type::Reference(_)) {
            return false;
        }
    }
    found
        && !matches!(&method.sig.output, ReturnType::Type(_, ty) if matches!(ty.as_ref(), Type::Reference(_)))
}

pub(super) fn call(definition: &Definition, method: &ImplItemFn) -> syn::Result<Tokens> {
    let owned = super::types::alias_use(
        definition,
        None,
        &format_ident!("Owned"),
        &syn::parse_quote!(Self),
    );
    let output_ty = match &method.sig.output {
        ReturnType::Default => syn::parse_quote!(()),
        ReturnType::Type(_, ty) => *ty.clone(),
    };
    let output = super::types::alias_use(
        definition,
        Some(method),
        &format_ident!("Output"),
        &output_ty,
    );
    let mut plans = Vec::new();
    let mut imports = Vec::new();
    let mut inputs = Vec::new();
    for (index, input) in method.sig.inputs.iter().skip(1).enumerate() {
        let FnArg::Typed(input) = input else {
            unreachable!()
        };
        let binding = format_ident!("argument_{index}");
        imports.push(quote!(let #binding = arguments.next().expect("arity checked");));
        let Type::BareFn(function) = input.ty.as_ref() else {
            let alias = super::types::alias_use(
                definition,
                Some(method),
                &format_ident!("Argument{index}"),
                &input.ty,
            );
            let plan = format_ident!("argument_plan_{index}");
            plans.push(quote!(let #plan = call.plan::<#alias>(call.argument_type(#index))?;));
            imports.push(quote!(let #binding = call.decode_with(#binding, &#plan)?;));
            inputs.push(quote!(#binding));
            continue;
        };
        let parameter_types = format_ident!("callback_{index}_parameters");
        let result_type = format_ident!("callback_{index}_result");
        plans.push(quote! {
            let crate::Type::Function { parameters: Some(#parameter_types), return_type: #result_type } = call.argument_type(#index) else {
                return Err("native callback requires a complete function signature".into());
            };
        });
        let mut closure_inputs = Vec::new();
        let mut encoded = Vec::new();
        let mut captures = Vec::new();
        for (position, input) in function.inputs.iter().enumerate() {
            let shared = matches!(&input.ty, Type::Reference(_));
            let ty = match &input.ty {
                Type::Reference(reference) => reference.elem.as_ref(),
                ty => ty,
            };
            let alias = super::types::alias_use(
                definition,
                Some(method),
                &format_ident!("Callback{index}Input{position}"),
                ty,
            );
            let argument = format_ident!("callback_{index}_argument_{position}");
            let plan = format_ident!("callback_{index}_plan_{position}");
            if shared {
                plans.push(quote! {
                    let crate::Type::Reference { inner, .. } = &#parameter_types[#position] else { return Err("callback shared input requires a reference type".into()); };
                    let #plan = call.plan::<#alias>(inner)?;
                });
                closure_inputs.push(quote!(#argument: &#alias));
                encoded.push(quote!({ #plan.validate_output(#argument)?; super::super::callback::shared_argument(#argument) }));
            } else {
                plans.push(quote!(let #plan = call.plan::<#alias>(&#parameter_types[#position])?;));
                closure_inputs.push(quote!(#argument: #alias));
                encoded.push(quote!(call.encode_with(#argument, #plan)?));
            }
            captures.push(quote!(let #plan = &#plan;));
        }
        let output_type = match &function.output {
            ReturnType::Default => syn::parse_quote!(()),
            ReturnType::Type(_, ty) => *ty.clone(),
        };
        let output_alias = super::types::alias_use(
            definition,
            Some(method),
            &format_ident!("Callback{index}Output"),
            &output_type,
        );
        let output_plan = format_ident!("callback_{index}_output");
        plans.push(quote!(let #output_plan = call.plan::<#output_alias>(#result_type)?;));
        inputs.push(quote! {{
            let call = &call;
            let callback = &callback;
            let #output_plan = &#output_plan;
            #(#captures)*
            move |#(#closure_inputs),*| -> Result<#output_alias, crate::runtime_builtins::NativeCallError<E>> {
                let arguments = vec![#(#encoded),*];
                let value = callback.try_borrow_mut().map_err(|_| "reentrant native callback")?(&#binding, arguments)
                    .map_err(crate::runtime_builtins::NativeCallError::Callback)?;
                call.decode_with(value, #output_plan).map_err(crate::runtime_builtins::NativeCallError::Bridge)
            }
        }});
    }
    let name = format_ident!("__rils_try_{}", method.sig.ident);
    Ok(quote! {
        let call = super::super::enum_call::Call::prepare(symbol, &arguments, context, expected)?;
        let receiver_plan = call.plan::<#owned>(call.receiver_type())?;
        let output_plan = call.plan::<#output>(call.result_type())?;
        #(#plans)*
        let mut arguments = arguments.into_iter();
        let receiver = arguments.next().expect("arity checked");
        #(#imports)*
        let native_self = call.decode_with(receiver, &receiver_plan)?;
        let callback = std::cell::RefCell::new(callback);
        let result = native_self.#name(#(#inputs),*)?;
        Ok(call.encode_with(result, &output_plan)?)
    })
}
