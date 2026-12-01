//! Emit the symbol lookup and the callable from the same declaration bodies.
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

pub(crate) type Entry = (String, TokenStream);

/// One static declaration per generated adapter that needs runtime type conversion.
pub(crate) fn member_site(symbol: &str) -> TokenStream {
    quote! {{
        static SITE: crate::runtime_builtins::MemberSite = crate::runtime_builtins::MemberSite::new(#symbol);
        &SITE
    }}
}

#[derive(Clone, Copy)]
pub(crate) enum Table {
    Borrowed,
    Owned,
    Constructor,
    Context,
    ContextOwned,
    Callback,
}

impl Table {
    pub(crate) fn emit(self, entries: impl IntoIterator<Item = Entry>) -> TokenStream {
        self.with_prelude(entries, TokenStream::new())
    }

    pub(crate) fn with_prelude(
        self,
        entries: impl IntoIterator<Item = Entry>,
        prelude: TokenStream,
    ) -> TokenStream {
        // These are the call ABIs shared by individual declaration exports and
        // the aggregate registry. The by-name wrapper adds only the symbol.
        let signature: syn::Signature = match self {
            Self::Borrowed => {
                syn::parse_quote!(fn symbol(arguments: &[crate::Value]) -> Result<crate::Value, String>)
            }
            Self::Owned => {
                syn::parse_quote!(fn owned_symbol(arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext) -> Result<crate::Value, String>)
            }
            Self::Constructor => {
                syn::parse_quote!(fn constructor_symbol(arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>) -> Result<crate::Value, String>)
            }
            Self::Context => {
                syn::parse_quote!(fn context_symbol<C: rils_native::NativeCallContext>(arguments: &[C::Value], context: &mut C) -> Result<C::Value, C::Error>)
            }
            Self::ContextOwned => {
                syn::parse_quote!(fn context_owned_symbol<C: rils_native::NativeCallContext>(arguments: Vec<C::Value>, context: &mut C) -> Result<C::Value, C::Error>)
            }
            Self::Callback => {
                syn::parse_quote!(fn callback_symbol<E>(arguments: Vec<crate::Value>, context: &crate::runtime_builtins::NativeOwnedContext, expected: Option<&crate::Type>, callback: &mut crate::runtime_builtins::NativeCallback<'_, E>) -> Result<crate::Value, crate::runtime_builtins::NativeCallError<E>>)
            }
        };
        let suffix = &signature.ident;
        let generics = &signature.generics;
        let inputs = &signature.inputs;
        let syn::ReturnType::Type(_, result) = &signature.output else {
            unreachable!()
        };
        let link = format_ident!("link_{suffix}");
        let call = format_ident!("call_{suffix}");
        let (names, types): (Vec<_>, Vec<_>) = inputs
            .iter()
            .map(|arg| {
                let syn::FnArg::Typed(arg) = arg else {
                    unreachable!()
                };
                (&arg.pat, &arg.ty)
            })
            .unzip();
        let (symbols, bodies): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
        // A context borrows the VM only for the duration of a call. Keep its
        // concrete Rust type (and that borrow) generic on the invocation.
        if matches!(self, Self::Context | Self::ContextOwned) {
            let entry = format_ident!(
                "{}",
                if matches!(self, Self::Context) {
                    "ContextEntry"
                } else {
                    "OwnedContextEntry"
                }
            );
            let predicate = format_ident!("is_{suffix}");
            let variants: Vec<_> = (0..symbols.len())
                .map(|index| format_ident!("Method{index}"))
                .collect();
            return quote! {
                #[derive(Clone, Copy)]
                pub enum #entry { #(#variants),* }
                impl #entry {
                    pub fn call #generics(self, #inputs) -> #result {
                        match self { #(Self::#variants => { #bodies }),* }
                    }
                }
                pub fn #link(symbol: &str) -> Option<#entry> {
                    match symbol { #(#symbols => Some(#entry::#variants),)* _ => None }
                }
                pub fn #predicate(symbol: &str) -> bool { #link(symbol).is_some() }
                pub fn #call #generics(symbol: &str, #inputs) -> Option<#result> {
                    Some(#link(symbol)?.call(#(#names),*))
                }
            };
        }
        let handlers = symbols.iter().zip(bodies).map(|(symbol, body)| {
            quote! {
                #symbol => Some(|#(#names),*| { #prelude #body }),
            }
        });
        let predicate = (!matches!(self, Self::Borrowed)).then(|| {
            let name = format_ident!("is_{suffix}");
            quote! { pub fn #name(symbol: &str) -> bool { false #(|| symbol == #symbols)* } }
        });
        quote! {
            #[allow(unused_variables)]
            pub fn #link #generics(symbol: &str) -> Option<fn(#(#types),*) -> #result> {
                match symbol { #(#handlers)* _ => None }
            }
            pub fn #call #generics(symbol: &str, #inputs) -> Option<#result> {
                Some(#link(symbol)?(#(#names),*))
            }
            #predicate
        }
    }
}
