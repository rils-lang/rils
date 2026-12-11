//! Basic traits shared by the host-independent standard library.

use rils_stdlib_macros::decl_rils;

pub(crate) mod derive;
mod hash_derive;

/// Marker for host-defined flag enums. The Rils implementation is registered
/// by the host, so this Rust trait has no blanket implementation.
pub trait BitFlagsMarker {}

#[decl_rils(core::default)]
pub(crate) mod default_native {
    use rils_syntax::{
        ast::Stmt,
        default::{DefaultPlan, default_plan},
        parser::ParseError,
        quote::QuotedStatement,
        rils_quote, rils_quote_tokens,
        types::Type,
    };

    /// Types with a canonical default value.
    #[rils_trait]
    pub trait Default: ::core::default::Default {
        /// Constructs the default value for this type.
        fn default() -> Self;
    }

    /// Generates a fieldwise default constructor.
    #[rils_derive(Default)]
    fn derive_default(statement: &Stmt) -> Result<Option<QuotedStatement>, ParseError> {
        let Stmt::Struct {
            name,
            generic_parameters,
            fields,
            ..
        } = statement
        else {
            return Err(ParseError {
                message: "Default can currently only be derived for structs".into(),
                span: match statement {
                    Stmt::Enum { span, .. } => *span,
                    _ => Default::default(),
                },
            });
        };
        let mut required = std::collections::HashSet::new();
        let field_defaults = fields
            .iter()
            .map(|field| {
                let ty = &field.type_annotation;
                let plan = default_plan(ty).ok_or_else(|| ParseError {
                    message: format!(
                        "cannot derive Default for `{name}`: field `{}` of type `{ty}` does not implement Default",
                        field.name
                    ),
                    span: field.span,
                })?;
                collect_required_bounds(&plan, &mut required);
                let field_name = &field.name;
                Ok(rils_quote_tokens!(#field_name: <#ty as Default>::default()))
            })
            .collect::<Result<Vec<_>, ParseError>>()?;
        let parameters = generic_parameters
            .iter()
            .map(|parameter| {
                let mut bounds = parameter.bounds.clone();
                if required.contains(&parameter.name)
                    && !bounds.iter().any(|bound| bound == &Type::named("Default"))
                {
                    bounds.push(Type::named("Default"));
                }
                if bounds.is_empty() {
                    parameter.name.clone()
                } else {
                    format!(
                        "{}: {}",
                        parameter.name,
                        bounds
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(" + ")
                    )
                }
            })
            .collect::<Vec<_>>();
        let names = generic_parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect::<Vec<_>>();
        let impl_generics = if parameters.is_empty() {
            String::new()
        } else {
            format!("<{}>", parameters.join(", "))
        };
        let type_arguments = if names.is_empty() {
            String::new()
        } else {
            format!("<{}>", names.join(", "))
        };
        let body = rils_quote_tokens!(#name { #(#field_defaults),* });
        let quoted = rils_quote! {
            impl #impl_generics Default for #name #type_arguments {
                fn default() -> Self {
                    (#body)
                }
            }
        };
        Ok(Some(quoted))
    }

    fn collect_required_bounds(
        plan: &DefaultPlan,
        required: &mut std::collections::HashSet<String>,
    ) {
        match plan {
            DefaultPlan::TraitCall(Type::Variable(name)) => {
                required.insert(name.clone());
            }
            DefaultPlan::Tuple(elements) => {
                for element in elements {
                    collect_required_bounds(element, required);
                }
            }
            DefaultPlan::Array { element, .. } => collect_required_bounds(element, required),
            _ => {}
        }
    }
}

#[decl_rils(core::cmp)]
pub(crate) mod eq_native {
    use rils_syntax::{ast::Stmt, parser::ParseError, quote::QuotedStatement};

    /// Values with reflexive equality suitable for hashed collections.
    #[rils_trait]
    pub trait Eq: ::core::cmp::Eq + super::super::comparison::PartialEq {}

    #[rils_derive(Eq, fields(core::cmp::Eq))]
    fn derive_eq(statement: &Stmt) -> Result<Option<QuotedStatement>, ParseError> {
        super::derive_key_marker(statement, "core::cmp::Eq")
    }
}

#[decl_rils(core::hash)]
pub(crate) mod hash_native {
    use rils_syntax::{ast::Stmt, parser::ParseError, quote::QuotedStatement};

    /// Receives bytes and produces a hash value for a single hashing operation.
    #[rils_trait]
    pub trait Hasher: ::core::hash::Hasher {
        /// Returns the hash for the bytes written so far without resetting the state.
        fn finish(&self) -> u64;

        /// Adds a byte sequence to the current hashing state.
        fn write(&mut self, bytes: &[u8]);

        /// Writes a single `u8` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_u8)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_u8(&mut self, i: u8);

        /// Writes a single `u16` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_u16)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_u16(&mut self, i: u16);

        /// Writes a single `u32` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_u32)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_u32(&mut self, i: u32);

        /// Writes a single `u64` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_u64)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_u64(&mut self, i: u64);

        /// Writes a single `u128` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_u128)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_u128(&mut self, i: u128);

        /// Writes a single `usize` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_usize)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_usize(&mut self, i: usize);

        /// Writes a single `i8` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_i8)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_i8(&mut self, i: i8);

        /// Writes a single `i16` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_i16)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_i16(&mut self, i: i16);

        /// Writes a single `i32` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_i32)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_i32(&mut self, i: i32);

        /// Writes a single `i64` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_i64)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_i64(&mut self, i: i64);

        /// Writes a single `i128` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_i128)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_i128(&mut self, i: i128);

        /// Writes a single `isize` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_isize)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_isize(&mut self, i: isize);

        /// Writes a length prefix into this hasher, as part of being given a
        /// variable-length sequence of values.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_length_prefix)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_length_prefix(&mut self, len: usize);

        /// Writes a single `str` into this hasher.
        #[rils_native_default]
        #[rils_context(rils_stdlib::stdlib::hash::context::write_str)]
        #[rils_callback_receiver(core::hash::Hasher, write, 0)]
        fn write_str(&mut self, s: &str);
    }

    /// Values that can be used as hash collection keys.
    #[rils_trait]
    pub trait Hash: ::core::hash::Hash {
        /// Feeds this value into the supplied hashing state.
        #[rils_context(rils_stdlib::stdlib::hash::context::hash)]
        #[rils_callback(core::hash::Hash, hash, 1)]
        fn hash<H: Hasher>(&self, state: &mut H);
    }

    #[rils_derive(Hash, fields(core::hash::Hash))]
    fn derive_hash(statement: &Stmt) -> Result<Option<QuotedStatement>, ParseError> {
        super::hash_derive::expand(statement)
    }
}

#[decl_rils(core::bit_flags)]
pub(crate) mod bit_flags_native {
    /// Enum values whose discriminants may be combined as a bit set.
    #[rils_trait]
    pub trait BitFlags: super::BitFlagsMarker {}
}

fn derive_key_marker(
    statement: &rils_syntax::ast::Stmt,
    trait_name: &str,
) -> Result<Option<rils_syntax::quote::QuotedStatement>, rils_syntax::parser::ParseError> {
    use rils_syntax::{ast::Stmt, rils_quote};

    let (name, generics) = match statement {
        Stmt::Struct {
            name,
            generic_parameters,
            ..
        } => (name, generic_parameters),
        Stmt::Enum {
            name,
            generic_parameters,
            ..
        } => (name, generic_parameters),
        _ => unreachable!("derive attributes occur on types"),
    };
    let (impl_generics, type_arguments) = derive::generics(generics, trait_name);
    Ok(Some(
        rils_quote! { impl #impl_generics #trait_name for #name #type_arguments {} },
    ))
}

#[decl_rils(core::clone)]
pub(crate) mod clone_native {
    use rils_syntax::{
        ast::{EnumVariant, Stmt},
        parser::ParseError,
        quote::QuotedStatement,
        rils_quote, rils_quote_tokens,
    };

    /// Explicit owned duplication.
    #[rils_trait]
    pub trait Clone: ::core::clone::Clone {
        /// Explicitly duplicates an owned value.
        #[rils_context(rils_stdlib::stdlib::clone::context::clone)]
        #[rils_callback_receiver(core::clone::Clone, clone, 0)]
        fn clone(&self) -> Self;
    }

    /// Generates a fieldwise `Clone` implementation for a struct or enum.
    #[rils_derive(Clone)]
    fn derive_clone(statement: &Stmt) -> Result<Option<QuotedStatement>, ParseError> {
        let (name, generic_parameters, body) = match statement {
            Stmt::Struct {
                name,
                generic_parameters,
                fields,
                ..
            } => {
                let field_clones = fields.iter().map(|field| {
                    let field_name = &field.name;
                    let field_type = &field.type_annotation;
                    rils_quote_tokens!(#field_name: <#field_type as Clone>::clone(&self.#field_name))
                });
                (
                    name,
                    generic_parameters,
                    rils_quote_tokens!(#name { #(#field_clones),* }),
                )
            }
            Stmt::Enum {
                name,
                generic_parameters,
                variants,
                ..
            } => {
                let constructor = if generic_parameters.is_empty() {
                    name.as_str()
                } else {
                    "Self"
                };
                let arms = variants
                    .iter()
                    .map(|variant| clone_arm(name, constructor, variant))
                    .collect::<Vec<_>>();
                (
                    name,
                    generic_parameters,
                    rils_quote_tokens!(match self { #(#arms),* }),
                )
            }
            _ => unreachable!("derive attributes occur on types"),
        };
        let (impl_generics, type_arguments) = super::derive::generics(generic_parameters, "Clone");
        Ok(Some(rils_quote! {
            impl #impl_generics Clone for #name #type_arguments {
                fn clone(&self) -> Self {
                    #body
                }
            }
        }))
    }

    fn clone_arm(owner: &str, constructor: &str, variant: &EnumVariant) -> String {
        match variant {
            EnumVariant::Unit { name, .. } => {
                rils_quote_tokens!(#owner::#name => #constructor::#name)
            }
            EnumVariant::Tuple { name, fields, .. } => {
                let bindings = (0..fields.len())
                    .map(|index| format!("__rils_field_{index}"))
                    .collect::<Vec<_>>();
                let clones = fields
                    .iter()
                    .zip(&bindings)
                    .map(|(ty, binding)| rils_quote_tokens!(<#ty as Clone>::clone(#binding)));
                let patterns = &bindings;
                rils_quote_tokens!(#owner::#name(#(#patterns),*) => #constructor::#name(#(#clones),*))
            }
            EnumVariant::Record { name, fields, .. } => {
                let bindings = (0..fields.len())
                    .map(|index| format!("__rils_field_{index}"))
                    .collect::<Vec<_>>();
                let patterns = fields.iter().zip(&bindings).map(|(field, binding)| {
                    let field_name = &field.name;
                    rils_quote_tokens!(#field_name: #binding)
                });
                let clones = fields.iter().zip(&bindings).map(|(field, binding)| {
                    let field_name = &field.name;
                    let field_type = &field.type_annotation;
                    rils_quote_tokens!(#field_name: <#field_type as Clone>::clone(#binding))
                });
                rils_quote_tokens!(#owner::#name { #(#patterns),* } => #constructor::#name { #(#clones),* })
            }
        }
    }
}

#[decl_rils(core::clone)]
pub(crate) mod copy_native {
    use rils_syntax::{ast::Stmt, parser::ParseError, quote::QuotedStatement, rils_quote};

    /// Values duplicated by ordinary reads.
    #[rils_trait]
    pub trait Copy: super::Clone + ::core::marker::Copy {}

    /// Generates the marker implementation; field eligibility is checked by Rils.
    #[rils_derive(Copy)]
    fn derive_copy(statement: &Stmt) -> Result<Option<QuotedStatement>, ParseError> {
        let (name, generic_parameters) = match statement {
            Stmt::Struct {
                name,
                generic_parameters,
                ..
            }
            | Stmt::Enum {
                name,
                generic_parameters,
                ..
            } => (name, generic_parameters),
            _ => unreachable!("derive attributes occur on types"),
        };
        let (impl_generics, type_arguments) = super::derive::generics(generic_parameters, "Copy");
        Ok(Some(
            rils_quote! { impl #impl_generics Copy for #name #type_arguments {} },
        ))
    }
}

pub use bit_flags_native::BitFlags;
pub use clone_native::Clone;
pub use copy_native::Copy;
pub use default_native::Default;
pub use eq_native::Eq;
pub use hash_native::{Hash, Hasher};
