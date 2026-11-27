//! Calls into a single-value storage wrapper, selected only by declared signatures.
use super::*;
use crate::native_entries::Table;
use proc_macro2::TokenStream as Tokens;

mod signature;
use signature::{Output, Signature};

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

    for method in &definition.methods {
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
        if !signature.has_input {
            borrowed.push(checked(quote! {
                let call = crate::runtime_builtins::opaque::Call::borrowed::<#rust>(#site, &arguments[0])?;
                let result = call.shared::<#rust, _>(|receiver| receiver.#name())?#fallible;
                #finish
            }));
            continue;
        }
        let has_receiver = signature.shared;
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
