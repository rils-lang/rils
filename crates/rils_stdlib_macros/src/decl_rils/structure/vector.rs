//! Native collection calls generated from storage, receiver, argument and result shapes.
use super::*;

mod call;
mod construction;
mod iteration;
mod schema;
mod signature;

pub(super) fn tokens(
    definition: &Definition,
    cursors: &cursor::Catalog,
) -> Option<proc_macro2::TokenStream> {
    match storage::kind(&definition.item) {
        Ok(Some(storage::Kind::Sequence)) => {}
        Ok(_) => return None,
        Err(error) => return Some(error.into_compile_error()),
    }
    let backend = match storage::parameter(&definition.item) {
        Ok(backend) => backend,
        Err(error) => return Some(error.into_compile_error()),
    };
    let (_, receiver) = backend?;
    Some(generate(definition, &receiver, cursors).unwrap_or_else(Error::into_compile_error))
}

fn generate(
    definition: &Definition,
    receiver: &Path,
    cursors: &cursor::Catalog,
) -> syn::Result<proc_macro2::TokenStream> {
    let native_backend = storage::native_backend(&definition.item)?;
    let parameters = storage::language_parameters(&definition.item)?;
    let element = storage::element_type(&definition.item)?;
    let schema = schema::tokens(&element, &parameters)?;
    let structural = structural::mapping(&definition.item)?;
    let target = structural
        .as_ref()
        .map(|mapping| {
            let target = mapping.tokens();
            quote!(Some(#target))
        })
        .unwrap_or_else(|| quote!(None));
    let count = parameters.len();
    let owner = structural
        .as_ref()
        .map(|mapping| mapping.name())
        .unwrap_or_else(|| definition.item.ident.to_string());
    let module = &definition.path;
    let generics = parameters
        .iter()
        .map(|_| quote!(rils_value::DynamicValue))
        .collect::<Vec<_>>();
    let mut borrowed = Vec::new();
    let mut owned = Vec::new();
    let mut symbols = Vec::new();
    let mut constructors = Vec::new();
    let mut constructor_symbols = Vec::new();
    let mut context_symbols = Vec::new();
    let mut contextual = Vec::new();
    for (method, implementation) in definition
        .methods
        .iter()
        .map(|method| (method, None))
        .chain(
            exported_trait_methods(definition)
                .map(|(method, implementation)| (method, Some(implementation))),
        )
    {
        let name = &method.sig.ident;
        let method_name = name.to_string();
        let symbol = format!("{}::{name}", quote!(#module).to_string().replace(' ', ""));
        let arity = method.sig.inputs.len();
        let markers = method
            .attrs
            .iter()
            .filter(|attr| attr.path().is_ident("rils_sequence_context"))
            .collect::<Vec<_>>();
        if !markers.is_empty() {
            if markers.len() != 1 || method.sig.receiver().is_none() {
                return Err(Error::new_spanned(
                    method,
                    "sequence context requires one handler on a receiver method",
                ));
            }
            let handler: Path = markers[0].parse_args()?;
            context_symbols.push(symbol.clone());
            contextual.push(quote! {
                #symbol => Some(if arguments.len() == #arity {
                    #handler(context, arguments, &SCHEMA)
                } else {
                    Err(format!("native method `{}` expects {} arguments, found {}", #symbol, #arity, arguments.len()).into())
                }),
            });
            continue;
        }
        let constructor = construction::input(method, &parameters);
        if let Some(input) = constructor {
            let body = construction::call(input, method, receiver, &owner, &generics);
            constructor_symbols.push(symbol.clone());
            constructors.push(quote!(#symbol => Some(#body),));
            borrowed.push(quote!(#symbol => Some(Err("native constructor requires an owned argument frame and a result type".into())),));
            continue;
        }
        let (body, takes_ownership) = if iteration::owned(
            method,
            implementation,
            &parameters,
            cursors,
        ) {
            (
                quote! {
                    super::super::sequence_access::with_owned_sequence(arguments, &SCHEMA, context, |storage| {
                        #receiver::<#(#generics,)* _>::with_storage(storage).#name()
                    })
                },
                true,
            )
        } else if iteration::supports(method, &parameters, cursors) {
            let (output, _) = signature::language_output(method)?;
            let item = cursors.item_type(&output).expect("validated cursor output");
            let item_pattern = type_patterns::with_parameters(
                &item,
                &parameters
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>(),
            )?;
            (
                quote! {
                    {
                    use rils_builtins::TypePattern;
                    super::super::sequence_access::with_borrowed_sequence(arguments, &SCHEMA, #method_name, #item_pattern, |storage| {
                        #receiver::<#(#generics,)* _>::with_storage(storage).#name()
                    })
                    }
                },
                false,
            )
        } else {
            let signature = signature::Signature::parse(method, &parameters)?;
            (
                call::tokens(method, receiver, &native_backend, &signature, &parameters),
                signature.owns_arguments(),
            )
        };
        let arm = quote! { #symbol => Some(if arguments.len() == #arity { #body }
        else { Err(format!("native method `{}` expects {} arguments, found {}", #symbol, #arity, arguments.len())) }), };
        if takes_ownership {
            symbols.push(symbol.clone());
            owned.push(arm);
            borrowed.push(quote!(#symbol => Some(Err("owned native call requires an owned argument frame".into())),));
        } else {
            borrowed.push(arm);
        }
    }
    let owned_dispatch = (!symbols.is_empty() || !constructor_symbols.is_empty()).then(|| quote! {
        pub fn is_owned_symbol(symbol: &str) -> bool { [#(#symbols),*].contains(&symbol) }
        pub fn call_owned_symbol(symbol: &str, arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext) -> Option<Result<crate::Value, String>> {
            match symbol { #(#owned)* _ => None }
        }
    });
    let constructor_dispatch = (!constructor_symbols.is_empty()).then(|| quote! {
        pub fn is_constructor_symbol(symbol: &str) -> bool { [#(#constructor_symbols),*].contains(&symbol) }
        pub fn call_constructor_symbol(symbol: &str, arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>) -> Option<Result<crate::Value, String>> {
            match symbol { #(#constructors)* _ => None }
        }
    });
    let context_dispatch = (!context_symbols.is_empty()).then(|| quote! {
        pub fn is_context_owned_symbol(symbol: &str) -> bool { [#(#context_symbols),*].contains(&symbol) }
        pub fn call_context_owned_symbol<C: rils_native::NativeCallContext>(symbol: &str, arguments: Vec<C::Value>, context: &mut C) -> Option<Result<C::Value, C::Error>> {
            match symbol { #(#contextual)* _ => None }
        }
    });
    Ok(quote! {
        const SCHEMA: rils_stdlib::storage::EntrySchema = rils_stdlib::storage::EntrySchema { target: #target, owner: #owner, parameters: #count, entry: #schema };
        pub fn call_symbol(symbol: &str, arguments: &[crate::Value]) -> Option<Result<crate::Value, String>> {
            match symbol { #(#borrowed)* _ => None }
        }
        #owned_dispatch
        #constructor_dispatch
        #context_dispatch
    })
}
