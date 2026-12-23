//! Optional derive macros for strongly-typed Rust host structs in Rils:
//! [`RilsType`], [`IntoRilsSlot`], [`FromRilsSlot`], and [`FromRilsRef`].

mod attrs;
mod expand;
mod model;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

/// Derives `RilsType` for a named-field or unit Rust `struct`.
///
/// # Attributes
/// - `#[rils(name = "path::ToStruct")]` — overrides the Rils nominal type name.
/// - `#[rils(crate = ::rils_bytecode)]` — overrides the Rils runtime crate path (defaults to `::rils`).
///
/// # Rejected inputs
/// ```compile_fail
/// use rils_host_macros::RilsType;
/// #[derive(RilsType)]
/// enum NotAStruct { A, B }
/// ```
///
/// ```compile_fail
/// use rils_host_macros::RilsType;
/// #[derive(RilsType)]
/// struct TupleStruct(i32, i32);
/// ```
///
/// ```compile_fail
/// use rils_host_macros::RilsType;
/// #[derive(RilsType)]
/// struct Borrowed<'a> { text: &'a str }
/// ```
#[proc_macro_derive(RilsType, attributes(rils))]
pub fn derive_rils_type(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match model::StructSpec::parse(&input) {
        Ok(spec) => expand::expand_rils_type(&spec).into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Derives `IntoRilsSlot` for a named-field or unit Rust `struct`.
///
/// Resolves all Rils record fields by name before writing any bytes and drops any already-written
/// fields in reverse order if a later field fails, preserving the `IntoRilsSlot` safety contract.
///
/// # Rejected inputs
/// ```compile_fail
/// use rils_host_macros::{IntoRilsSlot, RilsType};
/// #[derive(RilsType, IntoRilsSlot)]
/// struct DupFields {
///     #[rils(rename = "x")]
///     a: i32,
///     #[rils(rename = "x")]
///     b: i32,
/// }
/// ```
#[proc_macro_derive(IntoRilsSlot, attributes(rils))]
pub fn derive_into_rils_slot(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match model::StructSpec::parse(&input) {
        Ok(spec) => expand::expand_into_rils_slot(&spec).into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Derives `FromRilsSlot` for a named-field or unit Rust `struct`.
///
/// Consumes ownership of the Rils record slot by field name and drops any remaining live fields
/// on error, preserving the `FromRilsSlot` safety contract.
///
/// # Rejected inputs
/// ```compile_fail
/// use rils_host_macros::{FromRilsSlot, RilsType};
/// #[derive(RilsType, FromRilsSlot)]
/// #[rils(unknown_option = "x")]
/// struct BadAttr { x: i32 }
/// ```
#[proc_macro_derive(FromRilsSlot, attributes(rils))]
pub fn derive_from_rils_slot(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match model::StructSpec::parse(&input) {
        Ok(spec) => expand::expand_from_rils_slot(&spec).into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Derives `FromRilsRef` for a named-field or unit Rust `struct`, enabling `RefArg<Self>` in
/// `BytecodeHost::register_typed*` without moving or dropping the referenced VM slot.
#[proc_macro_derive(FromRilsRef, attributes(rils))]
pub fn derive_from_rils_ref(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match model::StructSpec::parse(&input) {
        Ok(spec) => expand::expand_from_rils_ref(&spec).into(),
        Err(err) => err.to_compile_error().into(),
    }
}
