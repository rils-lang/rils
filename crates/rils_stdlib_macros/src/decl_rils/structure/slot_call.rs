//! Calls into a single-value storage wrapper, selected only by declared signatures.
use super::*;
use crate::native_entries::Table;
use proc_macro2::TokenStream as Tokens;

mod signature;
use signature::{Output, Receiver, Signature};

pub(super) fn tokens(definition: &Definition) -> syn::Result<Option<Tokens>> {
    let Some(wrapper) = slot::wrapper(&definition.item)? else {
        return Ok(None);
    };
    let rust = slot::erased_type(&wrapper);
    let parameters = storage::language_parameters(&definition.item)?;
    let parameter = &parameters[0];
    let module = &definition.path;
    let mut borrowed = Vec::new();
    let mut owned = Vec::new();

    let mut constructors = Vec::new();

    for (method, implementation) in definition
        .methods
        .iter()
        .map(|method| (method, None))
        .chain(
            exported_trait_methods(definition)
                .map(|(method, implementation)| (method, Some(implementation))),
        )
    {
        let signature = Signature::parse(method, parameter)?;
        let name = &method.sig.ident;
        let symbol = format!("{}::{name}", quote!(#module).to_string().replace(' ', ""));
        let site = crate::native_entries::member_site(&symbol);
        let arity = method.sig.inputs.len();
        let checked = |body: Tokens| {
            (
                symbol.clone(),
                quote!(if arguments.len() == #arity { (|| { #body })() }
                    else { Err(format!("native method `{}` expects {} arguments, found {}", #symbol, #arity, arguments.len())) }),
            )
        };
        let finish = match signature.output {
            Output::Reference(mutable) => quote!(call.finish_projection(result, #mutable)),
            Output::SelfType => quote! {
                let result = call.opaque(result, &call.result_type())?;
                call.finish(result)
            },
            Output::Element => quote!(call.finish(result)),
            Output::Unit => quote! {
                let (): () = result;
                call.fresh_result_context();
                let result = call.scalar((), &call.result_type())?;
                call.finish(result)
            },
        };
        let fallible = signature.fallible.then(|| quote!(?));
        if signature.receiver == Receiver::Owned {
            let body = quote! {
                let mut call = crate::runtime_builtins::opaque::Call::owned::<#rust>(#site, &arguments, context, expected, true)?;
                let receiver = call.take::<#rust>(arguments.remove(0))?;
                let result = receiver.#name()#fallible;
                #finish
            };
            owned.push(checked(body));
            borrowed.push(checked(quote! {
                Err("owned native call requires an owned argument frame".into())
            }));
            continue;
        }
        if !signature.has_input {
            let call_init = if signature.receiver == Receiver::Mutable {
                quote!(crate::runtime_builtins::opaque::Call::borrowed_mut::<#rust>(#site, &arguments[0])?)
            } else {
                quote!(crate::runtime_builtins::opaque::Call::borrowed::<#rust>(#site, &arguments[0])?)
            };
            let invoke = if implementation.is_some() {
                match signature.output {
                    Output::Reference(false) => {
                        quote!(call.shared::<#rust, _>(|receiver| rils_stdlib::storage::SlotBorrow::borrow(receiver.storage()))??)
                    }
                    Output::Reference(true) => {
                        quote!(call.shared::<#rust, _>(|receiver| rils_stdlib::storage::SlotBorrow::borrow_mut(receiver.storage()))??)
                    }
                    _ => quote!(call.shared::<#rust, _>(|receiver| receiver.#name())?#fallible),
                }
            } else {
                quote!(call.shared::<#rust, _>(|receiver| receiver.#name())?#fallible)
            };
            borrowed.push(checked(quote! {
                let call = #call_init;
                let result = #invoke;
                #finish
            }));
            continue;
        }
        let has_receiver = signature.receiver == Receiver::Shared;
        let finish_update = signature
            .fallible
            .then(|| quote!(let result = result.finish();));
        let call = if has_receiver {
            quote! {
                let result = call.shared::<#rust, _>(|receiver| receiver.#name(value))?#fallible;
                call.commit_receiver_context()?;
                #finish_update
            }
        } else {
            quote!(let result = <#rust>::#name(value)#fallible;)
        };
        let body = quote! {
            let mut call = crate::runtime_builtins::opaque::Call::owned::<#rust>(#site, &arguments, context, expected, #has_receiver)?;
            let value = call.argument(arguments.pop().expect("arity checked"), 0)?;
            #call
            #finish
        };
        owned.push(checked(body.clone()));
        borrowed.push(checked(quote! {
            Err("owned native call requires an owned argument frame".into())
        }));
        if !has_receiver {
            constructors.push(checked(body));
        }
    }
    let borrowed = Table::Borrowed.emit(borrowed);
    let owned = (!owned.is_empty()).then(|| {
        Table::Owned.with_prelude(
            owned,
            quote!(let expected = None; let mut arguments = arguments;),
        )
    });
    let constructors = (!constructors.is_empty()).then(|| {
        Table::Constructor.with_prelude(constructors, quote!(let mut arguments = arguments;))
    });
    Ok(Some(quote! { #borrowed #constructors #owned }))
}

#[cfg(test)]
#[path = "../../../tests/unit/slot_storage.rs"]
mod tests;
