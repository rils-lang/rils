use rils_stdlib_macros::decl_rils;

#[decl_rils(core::result)]
mod native {
    use super::super::prelude::*;
    use ::core::hash::Hash;

    /// A successful value or a structured error.
    #[rils_enum]
    pub enum Result<T, E> {
        /// A successful result.
        Ok(T),
        /// A failed result.
        Err(E),
    }

    impl<T: rils_stdlib::native::bridge::NativeOutput, E: rils_stdlib::native::bridge::NativeOutput>
        rils_stdlib::native::bridge::NativeOutput for Result<T, E>
    {
        fn output_type() -> rils_stdlib::Type {
            rils_stdlib::Type::Result(Box::new(T::output_type()), Box::new(E::output_type()))
        }
        fn register(
            context: &impl rils_stdlib::native::bridge::OutputContext,
        ) -> std::result::Result<(), std::string::String> {
            context.register::<T>()?;
            context.register::<E>()?;
            Ok(())
        }
        fn prepare(
            context: &impl rils_stdlib::native::bridge::OutputContext,
        ) -> std::result::Result<rils_stdlib::native::bridge::OutputPlan<Self>, std::string::String>
        {
            let ok = context.plan::<T>()?;
            let error = context.plan::<E>()?;
            let layout = context.layout(&Self::output_type())?;
            Ok(rils_stdlib::native::bridge::OutputPlan::new(
                layout,
                move |value, layout| {
                    let (index, value) = match value {
                        Self::Ok(value) => (0, ok.encode(value)?),
                        Self::Err(value) => (1, error.encode(value)?),
                    };
                    rils_value::DynamicValue::variant(layout, index, value)
                },
            ))
        }
    }

    impl<T: rils_stdlib::native::bridge::NativeOutput, E: rils_stdlib::native::bridge::NativeOutput>
        rils_stdlib::native::bridge::NativeOutput for std::result::Result<T, E>
    {
        fn output_type() -> rils_stdlib::Type {
            Result::<T, E>::output_type()
        }
        fn register(
            context: &impl rils_stdlib::native::bridge::OutputContext,
        ) -> std::result::Result<(), std::string::String> {
            Result::<T, E>::register(context)
        }
        fn prepare(
            context: &impl rils_stdlib::native::bridge::OutputContext,
        ) -> std::result::Result<rils_stdlib::native::bridge::OutputPlan<Self>, std::string::String>
        {
            let plan = Result::<T, E>::prepare(context)?;
            let layout = plan.layout().clone();
            Ok(rils_stdlib::native::bridge::OutputPlan::new(
                layout,
                move |value, _| {
                    let converted = match value {
                        std::result::Result::Ok(v) => Result::Ok(v),
                        std::result::Result::Err(e) => Result::Err(e),
                    };
                    plan.encode(converted)
                },
            ))
        }
    }

    #[rils_impl]
    impl<T: PartialEq, E: PartialEq> PartialEq for Result<T, E> {
        /// Compares the active variant and its value.
        fn eq(&self, other: &Self) -> bool {
            match (self, other) {
                (Self::Ok(left), Self::Ok(right)) => left == right,
                (Self::Err(left), Self::Err(right)) => left == right,
                _ => false,
            }
        }
    }

    #[rils_impl]
    impl<T: Eq, E: Eq> Eq for Result<T, E> {}

    #[rils_impl]
    impl<T: Hash, E: Hash> ::core::hash::Hash for Result<T, E> {
        fn hash<H: ::core::hash::Hasher>(&self, state: &mut H) {
            match self {
                Self::Ok(value) => {
                    0_u8.hash(state);
                    value.hash(state);
                }
                Self::Err(error) => {
                    1_u8.hash(state);
                    error.hash(state);
                }
            }
        }
    }

    impl<T, E> Result<T, E> {
        /// Returns true for Ok.
        #[export_rils]
        pub fn is_ok(&self) -> bool {
            matches!(self, Self::Ok(_))
        }

        /// Returns true for Err.
        #[export_rils]
        pub fn is_err(&self) -> bool {
            matches!(self, Self::Err(_))
        }

        /// Returns true when Ok and the predicate accepts the contained value.
        #[export_rils]
        pub fn is_ok_and<F>(self, predicate: F) -> bool
        where
            F: FnOnce(T) -> bool,
        {
            match self {
                Self::Ok(value) => predicate(value),
                Self::Err(_) => false,
            }
        }

        /// Returns true when Err and the predicate accepts the contained error.
        #[export_rils]
        pub fn is_err_and<F>(self, predicate: F) -> bool
        where
            F: FnOnce(E) -> bool,
        {
            match self {
                Self::Ok(_) => false,
                Self::Err(error) => predicate(error),
            }
        }

        /// Converts Result<T, E> to Option<T>.
        #[export_rils]
        pub fn ok(self) -> Option<T> {
            match self {
                Self::Ok(value) => Option::Some(value),
                Self::Err(_) => Option::None,
            }
        }

        /// Converts Result<T, E> to Option<E>.
        #[export_rils]
        pub fn err(self) -> Option<E> {
            match self {
                Self::Ok(_) => Option::None,
                Self::Err(value) => Option::Some(value),
            }
        }

        /// Returns the Ok value or fails.
        #[export_rils]
        pub fn unwrap(self) -> T
        where
            E: std::fmt::Display,
        {
            match self {
                Self::Ok(value) => value,
                Self::Err(error) => panic!("called `unwrap` on Err({error})"),
            }
        }

        /// Returns the Ok value or the supplied default.
        #[export_rils]
        pub fn unwrap_or(self, default: T) -> T {
            match self {
                Self::Ok(value) => value,
                Self::Err(_) => default,
            }
        }

        /// Returns the Ok value or computes a fallback from the Err value.
        #[export_rils]
        pub fn unwrap_or_else<F>(self, fallback: F) -> T
        where
            F: FnOnce(E) -> T,
        {
            match self {
                Self::Ok(value) => value,
                Self::Err(error) => fallback(error),
            }
        }

        /// Returns the Ok value or fails with the supplied message.
        #[export_rils]
        pub fn expect(self, message: &str) -> T
        where
            E: std::fmt::Display,
        {
            match self {
                Self::Ok(value) => value,
                Self::Err(error) => panic!("{message}: {error}"),
            }
        }

        /// Returns the Err value or fails when the Result is Ok.
        #[export_rils]
        pub fn unwrap_err(self) -> E
        where
            T: std::fmt::Display,
        {
            match self {
                Self::Err(error) => error,
                Self::Ok(value) => panic!("called `unwrap_err` on Ok({value})"),
            }
        }

        /// Returns the Err value or fails with the supplied message when the Result is Ok.
        #[export_rils]
        pub fn expect_err(self, message: &str) -> E
        where
            T: std::fmt::Display,
        {
            match self {
                Self::Err(error) => error,
                Self::Ok(value) => panic!("{message}: {value}"),
            }
        }

        /// Maps an Ok value while preserving Err.
        #[export_rils]
        pub fn map<U, F>(self, transform: F) -> Result<U, E>
        where
            F: FnOnce(T) -> U,
        {
            match self {
                Self::Ok(value) => Result::Ok(transform(value)),
                Self::Err(error) => Result::Err(error),
            }
        }

        /// Applies the function to an Ok value or returns the supplied default.
        #[export_rils]
        pub fn map_or<U, F>(self, default: U, transform: F) -> U
        where
            F: FnOnce(T) -> U,
        {
            match self {
                Self::Ok(value) => transform(value),
                Self::Err(_) => default,
            }
        }

        /// Applies the transform to an Ok value or the fallback to an Err value.
        #[export_rils]
        pub fn map_or_else<U, D, F>(self, default: D, transform: F) -> U
        where
            D: FnOnce(E) -> U,
            F: FnOnce(T) -> U,
        {
            match self {
                Self::Ok(value) => transform(value),
                Self::Err(error) => default(error),
            }
        }

        /// Maps an Err value while preserving Ok.
        #[export_rils]
        pub fn map_err<F, Callback>(self, transform: Callback) -> Result<T, F>
        where
            Callback: FnOnce(E) -> F,
        {
            match self {
                Self::Ok(value) => Result::Ok(value),
                Self::Err(error) => Result::Err(transform(error)),
            }
        }

        /// Calls the supplied function for Ok and flattens its Result.
        #[export_rils]
        pub fn and_then<U, F>(self, transform: F) -> Result<U, E>
        where
            F: FnOnce(T) -> Result<U, E>,
        {
            match self {
                Self::Ok(value) => transform(value),
                Self::Err(error) => Result::Err(error),
            }
        }

        /// Calls the supplied fallback for Err and flattens its Result.
        #[export_rils]
        pub fn or_else<F, Callback>(self, fallback: Callback) -> Result<T, F>
        where
            Callback: FnOnce(E) -> Result<T, F>,
        {
            match self {
                Self::Ok(value) => Result::Ok(value),
                Self::Err(error) => fallback(error),
            }
        }
    }

    #[rils_impl]
    impl<T: Clone, E: Clone> Clone for Result<T, E> {
        fn clone(&self) -> Self {
            match self {
                Self::Ok(value) => Self::Ok(value.clone()),
                Self::Err(error) => Self::Err(error.clone()),
            }
        }
    }

    #[rils_impl]
    impl<T: Copy, E: Copy> Copy for Result<T, E> {}

    #[rils_source_impl]
    impl<T, E> core::result::Result<T, E> {
        /// Converts from `&Result<T, E>` to `Result<&T, &E>`.
        fn as_ref(&self) -> core::result::Result<&T, &E> {
            match self {
                core::result::Result::Ok(value) => core::result::Result::Ok(value),
                core::result::Result::Err(error) => core::result::Result::Err(error),
            }
        }

        /// Converts from `&mut Result<T, E>` to `Result<&mut T, &mut E>`.
        fn as_mut(&mut self) -> core::result::Result<&mut T, &mut E> {
            match self {
                core::result::Result::Ok(value) => core::result::Result::Ok(value),
                core::result::Result::Err(error) => core::result::Result::Err(error),
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::default::Default, E> core::result::Result<T, E> {
        /// Returns the contained `Ok` value or the default value of `T`.
        fn unwrap_or_default(self) -> T {
            match self {
                core::result::Result::Ok(value) => value,
                core::result::Result::Err(_) => <T as core::default::Default>::default(),
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Copy, E> core::result::Result<&T, E> {
        /// Maps a `Result<&T, E>` to a `Result<T, E>` by copying the contents of the `Ok` part.
        fn copied(self) -> core::result::Result<T, E> {
            match self {
                core::result::Result::Ok(value) => core::result::Result::Ok(*value),
                core::result::Result::Err(error) => core::result::Result::Err(error),
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Copy, E> core::result::Result<&mut T, E> {
        /// Maps a `Result<&mut T, E>` to a `Result<T, E>` by copying the contents of the `Ok` part.
        fn copied(self) -> core::result::Result<T, E> {
            match self {
                core::result::Result::Ok(value) => core::result::Result::Ok(*value),
                core::result::Result::Err(error) => core::result::Result::Err(error),
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Clone, E> core::result::Result<&T, E> {
        /// Maps a `Result<&T, E>` to a `Result<T, E>` by cloning the contents of the `Ok` part.
        fn cloned(self) -> core::result::Result<T, E> {
            match self {
                core::result::Result::Ok(value) => {
                    core::result::Result::Ok(core::clone::Clone::clone(value))
                }
                core::result::Result::Err(error) => core::result::Result::Err(error),
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Clone, E> core::result::Result<&mut T, E> {
        /// Maps a `Result<&mut T, E>` to a `Result<T, E>` by cloning the contents of the `Ok` part.
        fn cloned(self) -> core::result::Result<T, E> {
            match self {
                core::result::Result::Ok(value) => {
                    core::result::Result::Ok(core::clone::Clone::clone(&*value))
                }
                core::result::Result::Err(error) => core::result::Result::Err(error),
            }
        }
    }

    #[rils_source_impl]
    impl<T, E> core::result::Result<core::result::Result<T, E>, E> {
        /// Converts from `Result<Result<T, E>, E>` to `Result<T, E>`.
        fn flatten(self) -> core::result::Result<T, E> {
            match self {
                core::result::Result::Ok(inner) => inner,
                core::result::Result::Err(error) => core::result::Result::Err(error),
            }
        }
    }

    #[rils_source_impl]
    impl<T, E> core::result::Result<core::option::Option<T>, E> {
        /// Transposes a `Result` of an `Option` into an `Option` of a `Result`.
        fn transpose(self) -> core::option::Option<core::result::Result<T, E>> {
            match self {
                core::result::Result::Ok(core::option::Option::Some(value)) => {
                    core::option::Option::Some(core::result::Result::Ok(value))
                }
                core::result::Result::Ok(core::option::Option::None) => core::option::Option::None,
                core::result::Result::Err(error) => {
                    core::option::Option::Some(core::result::Result::Err(error))
                }
            }
        }
    }
}

pub use native::Result;

mod format;

pub const NATIVE_FORMAT_RESULT: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| matches!(layout.rils_type(), rils_syntax::Type::Result(_, _)),
        format::format,
    )
    .with_capability(|ty, kind| {
        use rils_syntax::{Type, format::FormatKind};
        if kind != FormatKind::Debug {
            return None;
        }
        match ty {
            Type::Result(ok, error) => Some(vec![*ok.clone(), *error.clone()]),
            _ => None,
        }
    });

impl<T: crate::native::bridge::NativeInput, E: crate::native::bridge::NativeInput>
    crate::native::bridge::NativeInput for Result<T, E>
{
    fn input_type() -> crate::Type {
        crate::Type::Result(Box::new(T::input_type()), Box::new(E::input_type()))
    }
    fn decode(
        mut value: rils_value::DynamicValue,
    ) -> std::result::Result<Self, std::string::String> {
        crate::native::bridge::check_input::<Self>(&value)?;
        match value
            .take_active_payload()?
            .ok_or("result has no payload")?
        {
            (0, item) => Ok(Self::Ok(T::decode(item)?)),
            (1, item) => Ok(Self::Err(E::decode(item)?)),
            _ => Err("invalid result tag".into()),
        }
    }
}

impl<T: crate::native::bridge::NativeInput, E: crate::native::bridge::NativeInput>
    crate::native::bridge::NativeInput for std::result::Result<T, E>
{
    fn input_type() -> crate::Type {
        <Result<T, E> as crate::native::bridge::NativeInput>::input_type()
    }
    fn decode(value: rils_value::DynamicValue) -> std::result::Result<Self, std::string::String> {
        Ok(
            match <Result<T, E> as crate::native::bridge::NativeInput>::decode(value)? {
                Result::Ok(value) => Ok(value),
                Result::Err(value) => Err(value),
            },
        )
    }
}
