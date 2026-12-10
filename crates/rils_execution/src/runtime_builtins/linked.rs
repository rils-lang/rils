//! Executable targets for verified standard-library imports. These contain only
//! declaration data and code. Values, services and callbacks come from the active VM.
use super::{
    NativeCallError, NativeOwnedContext, NativeServices, callback, context_call, native,
    native_trait,
};
use crate::{Type, Value};
use rils_builtins::{BuiltinKind, BuiltinSignature};

use native::{Borrowed, Callback, Constructor, Owned};
mod receiver;

pub trait NativeCallbacks<E> {
    fn invoke(&mut self, callable: &Value, arguments: Vec<Value>) -> Result<Value, E>;
    fn invoke_trait(
        &mut self,
        receiver: &Value,
        trait_type: &Type,
        method: &str,
        arguments: Vec<Value>,
    ) -> Result<Option<Value>, E>;
    fn invoke_owned_trait(
        &mut self,
        _receiver: Value,
        _trait_type: &Type,
        _method: &str,
        _arguments: Vec<Value>,
    ) -> Result<Option<Value>, E> {
        Ok(None)
    }
}

pub struct LinkedNative<E>(Target<E>);

enum Target<E> {
    Borrowed(Borrowed),
    CursorNextBorrowed(Borrowed),
    Owned(Owned),
    LazyAdapter(&'static str),
    IteratorConsumer(&'static str),
    Constructor(Constructor),
    Callback {
        call: Callback<E>,
        symbol: &'static str,
        contract: (&'static BuiltinSignature, usize),
    },
    Context(ContextTarget),
    Trait(Box<receiver::TraitMethod>),
    NumericMethod {
        symbol: &'static str,
        call: Borrowed,
    },
}

enum ContextTarget {
    Borrowed(native::ContextEntry),
    Owned(native::OwnedContextEntry, Option<usize>),
}

impl ContextTarget {
    fn call<E>(
        &self,
        arguments: Vec<Value>,
        declarations: &NativeOwnedContext,
        services: NativeServices,
        callbacks: &mut impl NativeCallbacks<E>,
    ) -> Result<Value, NativeCallError<E>> {
        if let Self::Owned(_, arity) = self {
            context_call::check_mutable_receiver(*arity, &arguments)?;
        }
        let mut context =
            context_call::Context::with_callbacks(&arguments, callbacks, declarations)?;
        context.services = services;
        match self {
            Self::Borrowed(call) => call.call(&arguments, &mut context),
            Self::Owned(call, _) => call.call(arguments, &mut context),
        }
    }
}

impl<E> LinkedNative<E> {
    /// Resolve a declaration in the installed standard library. Host imports
    /// are linked separately by the caller's capability provider.
    pub fn resolve(symbol: &str) -> Option<Self> {
        let function = rils_builtins::native_function(symbol)
            .or_else(|| rils_builtins::builtin_function(symbol));
        if function.is_some_and(|f| matches!(f.backend, rils_builtins::BuiltinBackend::Host(_))) {
            return None;
        }
        let target = if let Some(call) = native::link_constructor_symbol(symbol) {
            Target::Constructor(call)
        } else if super::lazy_adapters::is_lazy_adapter_symbol(symbol) {
            let static_sym =
                rils_builtins::native_member(symbol).and_then(|member| member.native_symbol)?;
            Target::LazyAdapter(static_sym)
        } else if super::lazy_adapters::is_iterator_consumer_symbol(symbol) {
            let static_sym =
                rils_builtins::native_member(symbol).and_then(|member| member.native_symbol)?;
            Target::IteratorConsumer(static_sym)
        } else if let Some(call) = native::link_context_owned_symbol(symbol) {
            Target::Context(ContextTarget::Owned(
                call,
                context_call::mutable_receiver_arity(symbol),
            ))
        } else if let Some(call) = native::link_callback_symbol(symbol) {
            let (symbol, contract) = if let Some(f) = function {
                (f.native_symbol?, (f.signature.as_ref()?, 0))
            } else {
                let member = rils_builtins::native_member(symbol)?;
                (
                    member.native_symbol?,
                    (
                        member.signature.as_ref()?,
                        usize::from(member.receiver.is_some()),
                    ),
                )
            };
            Target::Callback {
                call,
                symbol,
                contract,
            }
        } else if let Some(call) = native::link_owned_symbol(symbol) {
            Target::Owned(call)
        } else if let Some(call) = native::link_context_symbol(symbol) {
            Target::Context(ContextTarget::Borrowed(call))
        } else if let Some((owner, member)) = rils_builtins::native_member_owner(symbol)
            && owner.kind == BuiltinKind::Trait
        {
            Target::Trait(Box::new(receiver::TraitMethod::link(
                owner,
                member,
                native::link_symbol(symbol),
            )))
        } else if let Some(call) = native::link_symbol(symbol) {
            if super::lazy_adapters::is_cursor_next_symbol(symbol) {
                Target::CursorNextBorrowed(call)
            } else {
                Target::Borrowed(call)
            }
        } else {
            let (decl, target) = rils_builtins::intrinsic_by_symbol(symbol)?;
            let call = crate::numeric::link_intrinsic(decl.symbol, target)?;
            match decl.kind {
                rils_builtins::IntrinsicKind::AssociatedFunction => Target::Borrowed(call),
                rils_builtins::IntrinsicKind::Method => Target::NumericMethod {
                    symbol: decl.symbol,
                    call,
                },
            }
        };
        Some(Self(target))
    }

    pub fn needs_result_type(&self) -> bool {
        matches!(
            self.0,
            Target::Constructor(_)
                | Target::Callback { .. }
                | Target::LazyAdapter(_)
                | Target::IteratorConsumer(_)
        )
    }

    pub fn call(
        &self,
        arguments: Vec<Value>,
        declarations: &NativeOwnedContext,
        expected: Option<&Type>,
        services: NativeServices,
        callbacks: &mut impl NativeCallbacks<E>,
    ) -> Result<Value, NativeCallError<E>> {
        let result = match &self.0 {
            Target::Borrowed(call) => call(&arguments),
            Target::CursorNextBorrowed(call) => {
                if super::lazy_adapters::is_lazy_cursor_next_call(
                    "core::iter::Iter::next",
                    &arguments,
                ) {
                    return super::lazy_adapters::advance_cursor_next(
                        &arguments,
                        declarations,
                        callbacks,
                    );
                }
                call(&arguments)
            }
            Target::Owned(call) => call(arguments, declarations),
            Target::LazyAdapter(symbol) => {
                return super::lazy_adapters::construct_lazy_adapter_with_callbacks(
                    symbol,
                    arguments,
                    declarations,
                    expected,
                    None,
                    callbacks,
                );
            }
            Target::IteratorConsumer(symbol) => {
                return super::lazy_adapters::eval_iterator_consumer(
                    symbol,
                    arguments,
                    declarations,
                    expected,
                    None,
                    callbacks,
                );
            }
            Target::Constructor(call) => call(arguments, declarations, expected),
            Target::Callback {
                call,
                symbol,
                contract,
            } => {
                callback::check_arguments(symbol, (*contract.0, contract.1), &arguments)?;
                let value = call(arguments, declarations, expected, &mut |function, args| {
                    callbacks.invoke(function, args)
                })?;
                callback::check_result(value, expected)
            }
            Target::Context(target) => {
                return target.call(arguments, declarations, services, callbacks);
            }
            Target::Trait(method) => {
                if super::lazy_adapters::is_lazy_cursor_next_call("Iterator::next", &arguments) {
                    return super::lazy_adapters::advance_cursor_next(
                        &arguments,
                        declarations,
                        callbacks,
                    );
                }
                method.call(&arguments)
            }
            Target::NumericMethod { symbol, call } => {
                if let [Value::Native(object), tail @ ..] = arguments.as_slice()
                    && let Some(result) = object.call(symbol, tail)
                {
                    result
                } else {
                    call(&arguments)
                }
            }
        };
        result.map_err(Into::into)
    }
}
