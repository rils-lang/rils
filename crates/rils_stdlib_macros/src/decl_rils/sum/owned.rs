//! Calls use declaration-bound plans for each receiver, parameter and result.
use quote::{format_ident, quote};
use syn::{FnArg, ImplItemFn, ItemEnum, ReturnType, Type};

use super::super::{Definition, Tokens};

pub(super) fn is_str_ref(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Reference(reference)
            if reference.mutability.is_none()
                && matches!(
                    reference.elem.as_ref(),
                    Type::Path(path) if path.qself.is_none() && path.path.is_ident("str")
                )
    )
}

fn owned_type(ty: &Type) -> bool {
    match ty {
        Type::Path(path) => path.qself.is_none(),
        Type::Tuple(tuple) => tuple.elems.iter().all(owned_type),
        _ => false,
    }
}

fn owned_or_str_arg(ty: &Type) -> bool {
    owned_type(ty) || is_str_ref(ty)
}

pub(super) fn supports(item: &ItemEnum, method: &ImplItemFn) -> bool {
    let Some(receiver) = method.sig.receiver() else {
        return false;
    };
    let output = match &method.sig.output {
        ReturnType::Default => syn::parse_quote!(()),
        ReturnType::Type(_, output) => *output.clone(),
    };
    if !owned_type(&output) {
        return false;
    }
    if receiver.reference.is_some() && receiver.mutability.is_none() {
        // Borrowed generic fields cannot escape a native call as owned results.
        let names = item
            .generics
            .type_params()
            .map(|p| p.ident.to_string())
            .collect::<Vec<_>>();
        if super::types::contains_parameter(&output, &names) {
            return false;
        }
    }
    method
        .sig
        .inputs
        .iter()
        .skip(1)
        .all(|input| matches!(input, FnArg::Typed(input) if owned_or_str_arg(&input.ty)))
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
    let mut inputs = Vec::new();
    let mut imports = Vec::new();
    for (index, input) in method.sig.inputs.iter().skip(1).enumerate() {
        let FnArg::Typed(input) = input else {
            unreachable!()
        };
        let argument = format_ident!("argument_{}", index + 1);
        if is_str_ref(&input.ty) {
            imports.push(
                quote!(let #argument = call.decode_str(arguments.next().expect("arity checked"))?;),
            );
            inputs.push(quote!(#argument.as_str()));
            continue;
        }
        let alias = super::types::alias_use(
            definition,
            Some(method),
            &format_ident!("Argument{index}"),
            &input.ty,
        );
        let plan = format_ident!("argument_plan_{index}");
        plans.push(quote!(let #plan = call.plan::<#alias>(call.argument_type(#index))?;));
        imports.push(
            quote!(let #argument = call.decode_with(arguments.next().expect("arity checked"), &#plan)?;),
        );
        inputs.push(quote!(#argument));
    }
    let fallible = super::fallible::method(method).is_some();
    let name = if fallible {
        format_ident!("__rils_try_{}", method.sig.ident)
    } else {
        method.sig.ident.clone()
    };
    let invoke = quote!(native_self.#name(#(#inputs),*));
    let invoke_result = if fallible {
        quote!(#invoke)
    } else {
        quote!(Ok::<_, String>(#invoke))
    };
    let receiver = method.sig.receiver().unwrap();
    let body = if receiver.reference.is_none() {
        quote! { let native_self = call.decode_with(receiver, &receiver_plan)?; let result = #invoke_result?; call.encode_with(result, &output_plan) }
    } else if receiver.mutability.is_some() {
        quote! { let result = call.with_mut(&receiver, &receiver_plan, |native_self| #invoke_result)??; call.encode_with(result, &output_plan) }
    } else {
        quote! {
            let result = call.with_shared(&receiver, |view| {
                let native_self = <#owned as ::rils_stdlib::native::bridge::BoundBorrow>::borrow(&receiver_plan, view)?;
                #invoke_result
            })?;
            call.encode_with(result, &output_plan)
        }
    };
    Ok(quote! {
        let call = super::super::enum_call::Call::prepare(site, &arguments, context, None)?;
        let receiver_plan = call.plan::<#owned>(call.receiver_type())?;
        let output_plan = call.plan::<#output>(call.result_type())?;
        #(#plans)*
        let mut arguments = arguments.into_iter();
        let receiver = arguments.next().expect("arity checked");
        #(#imports)*
        #body
    })
}
