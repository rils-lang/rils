//! Host payload mappings owned by standard-library declarations.
use rils_value::{DynamicValueRef, NativeLeafRef};

/// Maps a Rust host type to the exact Rust payload stored for its Rils type.
pub trait RilsHostType: 'static {
    type Native: 'static;

    fn from_native(_value: Self::Native) -> Self
    where
        Self: Sized,
    {
        unreachable!("from_native is only implemented for sized host types")
    }
    fn as_native_ref(value: &Self::Native) -> &Self;

    /// Borrow a string slice (`&str`) directly without copying into an owned `String`.
    fn with_str_slice<R>(_value: &str, _callback: impl FnOnce(&Self) -> R) -> Result<R, String> {
        Err("expected a non-string host value".into())
    }

    /// Borrow a composed leaf. A type may use a different native
    /// representation for an inline field than for its standalone wrapper.
    fn with_composed_ref<R>(
        view: DynamicValueRef<'_>,
        callback: impl FnOnce(&Self) -> R,
    ) -> Result<R, String> {
        Self::with_leaf_ref(&view.leaf()?, callback)
    }

    /// Read a checked leaf from standalone, composed, or compatibility storage.
    fn with_leaf_ref<R>(
        leaf: &NativeLeafRef<'_>,
        callback: impl FnOnce(&Self) -> R,
    ) -> Result<R, String> {
        leaf.with_rust::<Self::Native, _>(|value| callback(Self::as_native_ref(value)))
    }
}

macro_rules! direct_host_type {
    ($($ty:ty),* $(,)?) => {$(
        impl RilsHostType for $ty {
            type Native = Self;

            fn from_native(value: Self::Native) -> Self { value }
            fn as_native_ref(value: &Self::Native) -> &Self { value }
        }
    )*};
}

direct_host_type!((), bool, char);

macro_rules! native_output {
    ($($ty:ty => $kind:expr),* $(,)?) => {$(
        impl crate::native::bridge::NativeInput for $ty {
            fn input_type() -> crate::Type { $kind }
            fn decode(value: rils_value::DynamicValue) -> Result<Self, String> {
                crate::native::bridge::check_input::<Self>(&value)?;
                value.into_rust::<Self>().map_err(|failure| failure.1)
            }
        }
        impl crate::native::bridge::NativeOutput for $ty {
            fn output_type() -> crate::Type { $kind }
            fn prepare(context: &impl crate::native::bridge::OutputContext) -> Result<crate::native::bridge::OutputPlan<Self>, String> {
                Ok(crate::native::bridge::OutputPlan::new(context.layout(&Self::output_type())?, |value, layout| rils_value::DynamicValue::from_rust(layout, value)))
            }
        }
    )*};
}
native_output! { () => crate::Type::Unit, bool => crate::Type::Bool, char => crate::Type::Char }

impl RilsHostType for String {
    type Native = crate::stdlib::string::String;

    fn from_native(value: Self::Native) -> Self {
        value.into()
    }

    fn as_native_ref(value: &Self::Native) -> &Self {
        value.as_ref()
    }

    fn with_str_slice<R>(value: &str, callback: impl FnOnce(&Self) -> R) -> Result<R, String> {
        let owned = value.to_owned();
        Ok(callback(&owned))
    }
}

impl RilsHostType for str {
    type Native = crate::stdlib::string::String;

    fn as_native_ref(value: &Self::Native) -> &Self {
        value.as_ref().as_str()
    }

    fn with_str_slice<R>(value: &str, callback: impl FnOnce(&Self) -> R) -> Result<R, String> {
        Ok(callback(value))
    }

    fn with_leaf_ref<R>(
        leaf: &NativeLeafRef<'_>,
        callback: impl FnOnce(&Self) -> R,
    ) -> Result<R, String> {
        let mut callback = Some(callback);
        leaf.with_rust::<Self::Native, _>(|value| {
            callback.take().unwrap()(Self::as_native_ref(value))
        })
        .or_else(|_| {
            leaf.with_rust::<crate::stdlib::path::PathBuf, _>(|path| {
                callback.take().unwrap()(path.as_str_raw())
            })
        })
    }
}
