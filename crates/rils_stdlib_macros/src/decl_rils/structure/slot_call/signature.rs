//! Signature contracts for single-value storage operations.
use super::*;

pub(super) enum Output {
    Unit,
    Element,
    SelfType,
    Reference(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Receiver {
    None,
    Owned,
    Shared,
    Mutable,
}

pub(super) struct Signature {
    pub receiver: Receiver,
    pub has_input: bool,
    pub output: Output,
    pub fallible: bool,
}

impl Signature {
    pub(super) fn parse(method: &ImplItemFn, parameter: &syn::Ident) -> syn::Result<Self> {
        let unsupported = || {
            Error::new_spanned(
                &method.sig,
                "slot method requires T -> Self, self -> T, &self with T -> ()/T, &self -> T/&T/&mut T, or &mut self -> &mut T",
            )
        };
        if !method.sig.generics.params.is_empty() || method.sig.generics.where_clause.is_some() {
            return Err(unsupported());
        }
        let receiver = match method.sig.receiver() {
            None => Receiver::None,
            Some(receiver) if receiver.reference.is_none() => Receiver::Owned,
            Some(receiver) if receiver.mutability.is_some() => Receiver::Mutable,
            Some(_) => Receiver::Shared,
        };
        let has_receiver = receiver != Receiver::None;
        let inputs = method
            .sig
            .inputs
            .iter()
            .skip(usize::from(has_receiver))
            .collect::<Vec<_>>();
        let has_input = match inputs.as_slice() {
            [] => false,
            [FnArg::Typed(input)] if is_parameter(&input.ty, parameter) => true,
            _ => return Err(unsupported()),
        };
        let override_type = method
            .attrs
            .iter()
            .find(|attr| attr.path().is_ident("rils_return"));
        let ty = if let Some(attr) = override_type {
            attr.parse_args()?
        } else {
            match &method.sig.output {
                ReturnType::Default => syn::parse_quote!(()),
                ReturnType::Type(_, ty) => *ty.clone(),
            }
        };
        let output = match &ty {
            Type::Tuple(tuple) if tuple.elems.is_empty() => Output::Unit,
            Type::Path(path) if path.path.is_ident("Self") => Output::SelfType,
            Type::Reference(reference) if is_parameter(&reference.elem, parameter) => {
                Output::Reference(reference.mutability.is_some())
            }
            ty if is_parameter(ty, parameter) => Output::Element,
            _ => return Err(unsupported()),
        };
        let valid = matches!(
            (&output, receiver, has_input),
            (Output::SelfType, Receiver::None, true)
                | (Output::Element, Receiver::Owned, false)
                | (Output::Unit | Output::Element, Receiver::Shared, true)
                | (
                    Output::Element | Output::Reference(_),
                    Receiver::Shared,
                    false
                )
                | (Output::Reference(true), Receiver::Mutable, false)
        );
        if !valid {
            return Err(unsupported());
        }
        Ok(Self {
            receiver,
            has_input,
            output,
            fallible: override_type.is_some(),
        })
    }
}

fn is_parameter(ty: &Type, parameter: &syn::Ident) -> bool {
    match ty {
        Type::Path(path) => path.qself.is_none() && path.path.is_ident(parameter),
        Type::Paren(ty) => is_parameter(&ty.elem, parameter),
        Type::Group(ty) => is_parameter(&ty.elem, parameter),
        _ => false,
    }
}
