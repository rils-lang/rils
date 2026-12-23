use rils_stdlib_macros::decl_rils;

#[decl_rils(core::option)]
mod native {
    use super::super::result::Result;
    use ::core::hash::Hash;
    /// An optional value.
    #[rils_enum]
    pub enum Option<T> {
        /// An absent optional value.
        None,
        /// A present optional value.
        Some(T),
    }

    impl<T: rils_stdlib::native::bridge::NativeOutput> rils_stdlib::native::bridge::NativeOutput
        for Option<T>
    {
        fn output_type() -> rils_stdlib::Type {
            rils_stdlib::Type::Option(Box::new(T::output_type()))
        }
        fn register(
            context: &impl rils_stdlib::native::bridge::OutputContext,
        ) -> std::result::Result<(), std::string::String> {
            context.register::<T>()?;
            Ok(())
        }
        fn prepare(
            context: &impl rils_stdlib::native::bridge::OutputContext,
        ) -> std::result::Result<rils_stdlib::native::bridge::OutputPlan<Self>, std::string::String>
        {
            let item = context.plan::<T>()?;
            let layout = context.layout(&Self::output_type())?;
            Ok(rils_stdlib::native::bridge::OutputPlan::new(
                layout,
                move |value, layout| match value {
                    Self::Some(value) => {
                        rils_value::DynamicValue::some(layout, item.encode(value)?)
                    }
                    Self::None => rils_value::DynamicValue::none(layout),
                },
            ))
        }
    }

    #[rils_impl]
    impl<T: PartialEq> PartialEq for Option<T> {
        /// Compares the active variant and its value.
        fn eq(&self, other: &Self) -> bool {
            match (self, other) {
                (Self::None, Self::None) => true,
                (Self::Some(left), Self::Some(right)) => left == right,
                _ => false,
            }
        }
    }

    #[rils_impl]
    impl<T: Eq> Eq for Option<T> {}

    #[rils_impl]
    impl<T: Hash> ::core::hash::Hash for Option<T> {
        fn hash<H: ::core::hash::Hasher>(&self, state: &mut H) {
            match self {
                Self::None => 0_u8.hash(state),
                Self::Some(value) => {
                    1_u8.hash(state);
                    value.hash(state);
                }
            }
        }
    }

    impl<T> Option<T> {
        /// Returns true when a value is present.
        #[export_rils]
        pub fn is_some(&self) -> bool {
            matches!(self, Self::Some(_))
        }

        /// Returns true when no value is present.
        #[export_rils]
        pub fn is_none(&self) -> bool {
            matches!(self, Self::None)
        }

        /// Returns the present value or fails.
        #[export_rils]
        pub fn unwrap(self) -> T {
            match self {
                Self::Some(value) => value,
                Self::None => panic!("called `unwrap` on `None`"),
            }
        }

        /// Returns the present value or the supplied default.
        #[export_rils]
        pub fn unwrap_or(self, default: T) -> T {
            match self {
                Self::Some(value) => value,
                Self::None => default,
            }
        }

        /// Returns the present value or computes a fallback lazily.
        #[export_rils]
        pub fn unwrap_or_else<F>(self, fallback: F) -> T
        where
            F: FnOnce() -> T,
        {
            match self {
                Self::Some(value) => value,
                Self::None => fallback(),
            }
        }

        /// Returns the present value or fails with the supplied message.
        #[export_rils]
        pub fn expect(self, message: &str) -> T {
            match self {
                Self::Some(value) => value,
                Self::None => panic!("{message}"),
            }
        }

        /// Transforms Option<T> into Result<T, E>, mapping Some(v) to Ok(v) and None to Err(error).
        #[export_rils]
        pub fn ok_or<E>(self, error: E) -> Result<T, E> {
            match self {
                Self::Some(value) => Result::Ok(value),
                Self::None => Result::Err(error),
            }
        }

        /// Transforms Option<T> into Result<T, E>, computing the error lazily for None.
        #[export_rils]
        pub fn ok_or_else<E, F>(self, error: F) -> Result<T, E>
        where
            F: FnOnce() -> E,
        {
            match self {
                Self::Some(value) => Result::Ok(value),
                Self::None => Result::Err(error()),
            }
        }

        /// Zips self with another Option, returning Some((a, b)) only when both are present.
        #[export_rils]
        pub fn zip<U>(self, other: Option<U>) -> Option<(T, U)> {
            match (self, other) {
                (Self::Some(left), Option::Some(right)) => Option::Some((left, right)),
                _ => Option::None,
            }
        }

        /// Returns true when a value is present and the predicate accepts it.
        #[export_rils]
        pub fn is_some_and<F>(self, predicate: F) -> bool
        where
            F: FnOnce(T) -> bool,
        {
            match self {
                Self::Some(value) => predicate(value),
                Self::None => false,
            }
        }

        /// Moves the value out, leaving None.
        #[export_rils]
        pub fn take(&mut self) -> Self {
            std::mem::replace(self, Self::None)
        }

        /// Returns this Option when present, otherwise the supplied Option.
        #[export_rils]
        pub fn or(self, other: Self) -> Self {
            match self {
                Self::Some(_) => self,
                Self::None => other,
            }
        }

        /// Returns the present Option only when exactly one operand is present.
        #[export_rils]
        pub fn xor(self, other: Self) -> Self {
            match (self, other) {
                (Self::Some(value), Self::None) | (Self::None, Self::Some(value)) => {
                    Self::Some(value)
                }
                _ => Self::None,
            }
        }

        /// Replaces the contained value and returns the previous Option.
        #[export_rils]
        pub fn replace(&mut self, value: T) -> Self {
            std::mem::replace(self, Self::Some(value))
        }

        /// Maps a present value with the supplied function.
        #[export_rils]
        pub fn map<U, F>(self, transform: F) -> Option<U>
        where
            F: FnOnce(T) -> U,
        {
            match self {
                Self::Some(value) => Option::Some(transform(value)),
                Self::None => Option::None,
            }
        }

        /// Applies the function to a present value or returns the supplied default.
        #[export_rils]
        pub fn map_or<U, F>(self, default: U, transform: F) -> U
        where
            F: FnOnce(T) -> U,
        {
            match self {
                Self::Some(value) => transform(value),
                Self::None => default,
            }
        }

        /// Applies the function to a present value or computes a default lazily.
        #[export_rils]
        pub fn map_or_else<U, D, F>(self, default: D, transform: F) -> U
        where
            D: FnOnce() -> U,
            F: FnOnce(T) -> U,
        {
            match self {
                Self::Some(value) => transform(value),
                Self::None => default(),
            }
        }

        /// Calls the supplied function for a present value and flattens its Option result.
        #[export_rils]
        pub fn and_then<U, F>(self, transform: F) -> Option<U>
        where
            F: FnOnce(T) -> Option<U>,
        {
            match self {
                Self::Some(value) => transform(value),
                Self::None => Option::None,
            }
        }

        /// Calls the supplied fallback only when the Option is None.
        #[export_rils]
        pub fn or_else<F>(self, fallback: F) -> Self
        where
            F: FnOnce() -> Self,
        {
            match self {
                Self::Some(_) => self,
                Self::None => fallback(),
            }
        }

        /// Keeps a present value only when the predicate accepts a shared borrow.
        #[export_rils]
        pub fn filter<F>(self, predicate: F) -> Self
        where
            F: FnOnce(&T) -> bool,
        {
            match self {
                Self::Some(value) if predicate(&value) => Self::Some(value),
                _ => Self::None,
            }
        }
    }

    #[rils_impl]
    impl<T> Default for Option<T> {
        /// Returns None without requiring a default value for the item type.
        fn default() -> Self {
            Self::None
        }
    }

    #[rils_impl]
    impl<T: Clone> Clone for Option<T> {
        fn clone(&self) -> Self {
            match self {
                Self::Some(value) => Self::Some(value.clone()),
                Self::None => Self::None,
            }
        }
    }

    #[rils_impl]
    impl<T: Copy> Copy for Option<T> {}

    #[rils_source_impl]
    impl<T> core::option::Option<T> {
        /// Converts from `&Option<T>` to `Option<&T>`.
        fn as_ref(&self) -> core::option::Option<&T> {
            match self {
                core::option::Option::Some(value) => core::option::Option::Some(value),
                core::option::Option::None => core::option::Option::None,
            }
        }

        /// Converts from `&mut Option<T>` to `Option<&mut T>`.
        fn as_mut(&mut self) -> core::option::Option<&mut T> {
            match self {
                core::option::Option::Some(value) => core::option::Option::Some(value),
                core::option::Option::None => core::option::Option::None,
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::default::Default> core::option::Option<T> {
        /// Returns the contained value or the default value of `T`.
        fn unwrap_or_default(self) -> T {
            match self {
                core::option::Option::Some(value) => value,
                core::option::Option::None => <T as core::default::Default>::default(),
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Copy> core::option::Option<&T> {
        /// Maps an `Option<&T>` to an `Option<T>` by copying the contents of the option.
        fn copied(self) -> core::option::Option<T> {
            match self {
                core::option::Option::Some(value) => core::option::Option::Some(*value),
                core::option::Option::None => core::option::Option::None,
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Copy> core::option::Option<&mut T> {
        /// Maps an `Option<&mut T>` to an `Option<T>` by copying the contents of the option.
        fn copied(self) -> core::option::Option<T> {
            match self {
                core::option::Option::Some(value) => core::option::Option::Some(*value),
                core::option::Option::None => core::option::Option::None,
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Clone> core::option::Option<&T> {
        /// Maps an `Option<&T>` to an `Option<T>` by cloning the contents of the option.
        fn cloned(self) -> core::option::Option<T> {
            match self {
                core::option::Option::Some(value) => {
                    core::option::Option::Some(core::clone::Clone::clone(value))
                }
                core::option::Option::None => core::option::Option::None,
            }
        }
    }

    #[rils_source_impl]
    impl<T: core::clone::Clone> core::option::Option<&mut T> {
        /// Maps an `Option<&mut T>` to an `Option<T>` by cloning the contents of the option.
        fn cloned(self) -> core::option::Option<T> {
            match self {
                core::option::Option::Some(value) => {
                    core::option::Option::Some(core::clone::Clone::clone(&*value))
                }
                core::option::Option::None => core::option::Option::None,
            }
        }
    }

    #[rils_source_impl]
    impl<T> core::option::Option<core::option::Option<T>> {
        /// Converts from `Option<Option<T>>` to `Option<T>`.
        fn flatten(self) -> core::option::Option<T> {
            match self {
                core::option::Option::Some(inner) => inner,
                core::option::Option::None => core::option::Option::None,
            }
        }
    }

    #[rils_source_impl]
    impl<T, E> core::option::Option<core::result::Result<T, E>> {
        /// Transposes an `Option` of a `Result` into a `Result` of an `Option`.
        fn transpose(self) -> core::result::Result<core::option::Option<T>, E> {
            match self {
                core::option::Option::Some(core::result::Result::Ok(value)) => {
                    core::result::Result::Ok(core::option::Option::Some(value))
                }
                core::option::Option::Some(core::result::Result::Err(error)) => {
                    core::result::Result::Err(error)
                }
                core::option::Option::None => core::result::Result::Ok(core::option::Option::None),
            }
        }
    }
}

pub use native::Option;

impl<T: rils_stdlib::native::bridge::NativeOutput> rils_stdlib::native::bridge::NativeOutput
    for std::option::Option<T>
{
    fn output_type() -> rils_stdlib::Type {
        <Option<T> as rils_stdlib::native::bridge::NativeOutput>::output_type()
    }
    fn register(
        context: &impl rils_stdlib::native::bridge::OutputContext,
    ) -> std::result::Result<(), std::string::String> {
        context.register::<T>()?;
        Ok(())
    }
    fn prepare(
        context: &impl rils_stdlib::native::bridge::OutputContext,
    ) -> Result<rils_stdlib::native::bridge::OutputPlan<Self>, String> {
        let native = context.plan::<Option<T>>()?;
        Ok(rils_stdlib::native::bridge::OutputPlan::new(
            native.layout()?,
            move |value, _| {
                native.encode(match value {
                    Some(value) => Option::Some(value),
                    None => Option::None,
                })
            },
        ))
    }
}

mod format;

pub const NATIVE_FORMAT_OPTION: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| matches!(layout.rils_type(), rils_syntax::Type::Option(_)),
        format::format,
    )
    .with_capability(|ty, kind| {
        use rils_syntax::{Type, format::FormatKind};
        if kind != FormatKind::Debug {
            return None;
        }
        match ty {
            Type::Option(item) => Some(vec![*item.clone()]),
            _ => None,
        }
    });

impl<T: crate::native::bridge::NativeInput> crate::native::bridge::NativeInput for Option<T> {
    fn input_type() -> crate::Type {
        crate::Type::Option(Box::new(T::input_type()))
    }
    fn decode(
        mut value: rils_value::DynamicValue,
    ) -> std::result::Result<Self, std::string::String> {
        crate::native::bridge::check_input::<Self>(&value)?;
        match value.take_active_payload()? {
            Some((_, item)) => Ok(Self::Some(T::decode(item)?)),
            None => Ok(Self::None),
        }
    }
}

impl<T: crate::native::bridge::NativeInput> crate::native::bridge::NativeInput
    for std::option::Option<T>
{
    fn input_type() -> crate::Type {
        <Option<T> as crate::native::bridge::NativeInput>::input_type()
    }
    fn decode(value: rils_value::DynamicValue) -> std::result::Result<Self, std::string::String> {
        Ok(
            match <Option<T> as crate::native::bridge::NativeInput>::decode(value)? {
                Option::Some(value) => Some(value),
                Option::None => None,
            },
        )
    }
}
