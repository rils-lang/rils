//! Zero-`Value` strongly-typed host handler traits (`RilsHostArgs`, `TypedHostHandler`,
//! `TypedFallibleHostHandler`) backing `BytecodeHost::register_typed*`.

use rils_native::{RawNativeError, RawSlot, RawVmContext};

use crate::types::Type;

use super::slots::{FromRilsSlot, IntoRilsSlot};

/// Low-level zero-`Value` host callback operating directly on linear VM frame slots.
///
/// Exposed for custom embeddings and downstream FFI/C ABI bridges (such as `rils-lang/rils-capi`)
/// that marshal scalar/handle values directly into VM stack memory without `Vec<Value>` boxing.
pub type RawHostFn =
    dyn Fn(&mut dyn RawVmContext, &[RawSlot], RawSlot) -> Result<(), RawNativeError>;

/// Tuple of strongly-typed parameter types accepted by [`crate::BytecodeHost::register_typed`]
/// and [`crate::BytecodeHost::register_typed_fallible`].
pub trait RilsHostArgs {
    /// Number of parameters expected by the host function.
    const ARITY: usize;

    /// Returns the Rils parameter types used to construct the host [`crate::types::FunctionSignature`].
    fn param_types() -> Vec<Type>;
}

/// Infallible strongly-typed Rust host function adapter (`Fn(A0, ...) -> Ret`).
pub trait TypedHostHandler<Args: RilsHostArgs, Ret: IntoRilsSlot> {
    /// Extracts arguments directly from `args`, invokes `self`, and writes the return value
    /// directly into `ret`.
    ///
    /// # Safety
    /// Non-reference slots in `args` must hold initialized values whose ownership is transferred
    /// to this call; `ret.ptr` must point to aligned uninitialized storage matching `ret.layout_id`.
    unsafe fn invoke_raw(
        &self,
        ctx: &mut dyn RawVmContext,
        args: &[RawSlot],
        ret: RawSlot,
    ) -> Result<(), RawNativeError>;
}

/// Fallible strongly-typed Rust host function adapter (`Fn(A0, ...) -> Result<Ret, String>`).
pub trait TypedFallibleHostHandler<Args: RilsHostArgs, Ret: IntoRilsSlot> {
    /// Extracts arguments directly from `args`, invokes `self`, and writes `Ok(val)` directly
    /// into `ret` or propagates `Err(msg)`.
    ///
    /// # Safety
    /// Non-reference slots in `args` must hold initialized values whose ownership is transferred
    /// to this call; `ret.ptr` must point to aligned uninitialized storage matching `ret.layout_id`.
    unsafe fn invoke_raw_fallible(
        &self,
        ctx: &mut dyn RawVmContext,
        args: &[RawSlot],
        ret: RawSlot,
    ) -> Result<(), RawNativeError>;
}

#[inline]
unsafe fn drop_remaining_owned_args(ctx: &dyn RawVmContext, args: &[RawSlot], start: usize) {
    for slot in &args[start..] {
        if !slot.is_ref {
            unsafe { ctx.drop_slot_in_place(slot.ptr, slot.layout_id) };
        }
    }
}

impl RilsHostArgs for () {
    const ARITY: usize = 0;

    fn param_types() -> Vec<Type> {
        Vec::new()
    }
}

impl<F, Ret> TypedHostHandler<(), Ret> for F
where
    F: Fn() -> Ret,
    Ret: IntoRilsSlot,
{
    #[inline]
    unsafe fn invoke_raw(
        &self,
        ctx: &mut dyn RawVmContext,
        args: &[RawSlot],
        ret: RawSlot,
    ) -> Result<(), RawNativeError> {
        if !args.is_empty() {
            unsafe { drop_remaining_owned_args(ctx, args, 0) };
            return Err(RawNativeError::new(format!(
                "typed host function expects 0 arguments, found {}",
                args.len()
            )));
        }
        let result = self();
        unsafe { result.write_to_slot(ret.ptr, ret.layout_id, ctx) }.map_err(RawNativeError::from)
    }
}

impl<F, Ret> TypedFallibleHostHandler<(), Ret> for F
where
    F: Fn() -> Result<Ret, String>,
    Ret: IntoRilsSlot,
{
    #[inline]
    unsafe fn invoke_raw_fallible(
        &self,
        ctx: &mut dyn RawVmContext,
        args: &[RawSlot],
        ret: RawSlot,
    ) -> Result<(), RawNativeError> {
        if !args.is_empty() {
            unsafe { drop_remaining_owned_args(ctx, args, 0) };
            return Err(RawNativeError::new(format!(
                "typed host function expects 0 arguments, found {}",
                args.len()
            )));
        }
        let result = self().map_err(RawNativeError::from)?;
        unsafe { result.write_to_slot(ret.ptr, ret.layout_id, ctx) }.map_err(RawNativeError::from)
    }
}

macro_rules! impl_typed_host_handler {
    ($arity:expr; $(($idx:tt, $T:ident, $var:ident)),+ $(,)?) => {
        impl<$($T: FromRilsSlot),+> RilsHostArgs for ($($T,)+) {
            const ARITY: usize = $arity;

            fn param_types() -> Vec<Type> {
                vec![$($T::rils_type()),+]
            }
        }

        impl<F, $($T: FromRilsSlot),+, Ret: IntoRilsSlot> TypedHostHandler<($($T,)+), Ret> for F
        where
            F: Fn($($T),+) -> Ret,
        {
            #[inline]
            unsafe fn invoke_raw(
                &self,
                ctx: &mut dyn RawVmContext,
                args: &[RawSlot],
                ret: RawSlot,
            ) -> Result<(), RawNativeError> {
                if args.len() != $arity {
                    unsafe { drop_remaining_owned_args(ctx, args, 0) };
                    return Err(RawNativeError::new(format!(
                        "typed host function expects {} arguments, found {}",
                        $arity,
                        args.len()
                    )));
                }
                $(
                    let $var = match unsafe { $T::read_from_slot(args[$idx].ptr, args[$idx].layout_id, ctx) } {
                        Ok(v) => v,
                        Err(msg) => {
                            unsafe { drop_remaining_owned_args(ctx, args, $idx + 1) };
                            return Err(RawNativeError::from(msg));
                        }
                    };
                )+
                let result = self($($var),+);
                unsafe { result.write_to_slot(ret.ptr, ret.layout_id, ctx) }
                    .map_err(RawNativeError::from)
            }
        }

        impl<F, $($T: FromRilsSlot),+, Ret: IntoRilsSlot>
            TypedFallibleHostHandler<($($T,)+), Ret> for F
        where
            F: Fn($($T),+) -> Result<Ret, String>,
        {
            #[inline]
            unsafe fn invoke_raw_fallible(
                &self,
                ctx: &mut dyn RawVmContext,
                args: &[RawSlot],
                ret: RawSlot,
            ) -> Result<(), RawNativeError> {
                if args.len() != $arity {
                    unsafe { drop_remaining_owned_args(ctx, args, 0) };
                    return Err(RawNativeError::new(format!(
                        "typed host function expects {} arguments, found {}",
                        $arity,
                        args.len()
                    )));
                }
                $(
                    let $var = match unsafe { $T::read_from_slot(args[$idx].ptr, args[$idx].layout_id, ctx) } {
                        Ok(v) => v,
                        Err(msg) => {
                            unsafe { drop_remaining_owned_args(ctx, args, $idx + 1) };
                            return Err(RawNativeError::from(msg));
                        }
                    };
                )+
                let result = self($($var),+).map_err(RawNativeError::from)?;
                unsafe { result.write_to_slot(ret.ptr, ret.layout_id, ctx) }
                    .map_err(RawNativeError::from)
            }
        }
    };
}

impl_typed_host_handler!(1; (0, A0, a0));
impl_typed_host_handler!(2; (0, A0, a0), (1, A1, a1));
impl_typed_host_handler!(3; (0, A0, a0), (1, A1, a1), (2, A2, a2));
impl_typed_host_handler!(4; (0, A0, a0), (1, A1, a1), (2, A2, a2), (3, A3, a3));
impl_typed_host_handler!(5; (0, A0, a0), (1, A1, a1), (2, A2, a2), (3, A3, a3), (4, A4, a4));
impl_typed_host_handler!(6; (0, A0, a0), (1, A1, a1), (2, A2, a2), (3, A3, a3), (4, A4, a4), (5, A5, a5));
impl_typed_host_handler!(7; (0, A0, a0), (1, A1, a1), (2, A2, a2), (3, A3, a3), (4, A4, a4), (5, A5, a5), (6, A6, a6));
impl_typed_host_handler!(8; (0, A0, a0), (1, A1, a1), (2, A2, a2), (3, A3, a3), (4, A4, a4), (5, A5, a5), (6, A6, a6), (7, A7, a7));
