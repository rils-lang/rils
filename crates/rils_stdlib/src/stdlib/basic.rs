//! Basic owned and formatting types exposed by the Rils standard library.

use rils_stdlib_macros::decl_rils;

pub const NATIVE_EQUALITY_UNIT: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<()>();
pub const NATIVE_EQUALITY_BOOL: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<bool>();
pub const NATIVE_EQUALITY_CHAR: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<char>();

pub const NATIVE_FORMAT_BOOL: rils_native::FormatRegistration =
    rils_native::FormatRegistration::of::<bool>()
        .with_type(|ty| ty == &rils_syntax::Type::Bool)
        .with_capability(|ty, kind| {
            (ty == &rils_syntax::Type::Bool
                && matches!(
                    kind,
                    rils_syntax::format::FormatKind::Display
                        | rils_syntax::format::FormatKind::Debug
                ))
            .then(Vec::new)
        });
pub const NATIVE_FORMAT_CHAR: rils_native::FormatRegistration =
    rils_native::FormatRegistration::of::<char>()
        .with_type(|ty| ty == &rils_syntax::Type::Char)
        .with_capability(|ty, kind| {
            (ty == &rils_syntax::Type::Char
                && matches!(
                    kind,
                    rils_syntax::format::FormatKind::Display
                        | rils_syntax::format::FormatKind::Debug
                ))
            .then(Vec::new)
        });

struct UnitFormat;
impl rils_native::LeafFormatPolicy<()> for UnitFormat {
    fn format(
        _: &(),
        formatter: &mut std::fmt::Formatter<'_>,
        spec: &rils_syntax::format::FormatSpec,
    ) -> Result<std::fmt::Result, String> {
        use rils_syntax::format::FormatKind;
        if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug)
            || (spec.kind == FormatKind::Display && spec.precision.is_some())
        {
            return Err("format specification is not supported for `()`".into());
        }
        Ok(formatter.write_str("()"))
    }
}

pub const NATIVE_FORMAT_UNIT: rils_native::FormatRegistration =
    rils_native::FormatRegistration::leaf::<(), UnitFormat>()
        .with_type(|ty| ty == &rils_syntax::Type::Unit)
        .with_capability(|ty, kind| {
            (ty == &rils_syntax::Type::Unit
                && matches!(
                    kind,
                    rils_syntax::format::FormatKind::Display
                        | rils_syntax::format::FormatKind::Debug
                ))
            .then(Vec::new)
        });

#[decl_rils(core::boxed)]
mod boxed {
    /// An owned heap indirection for recursive data structures.
    #[rils_struct]
    #[rils_fundamental]
    pub struct Box<T, #[rils_storage(slot(T), rils_stdlib::stdlib::basic::Box)] S = std::boxed::Box<T>>(
        S,
        std::marker::PhantomData<T>,
    );

    impl<T, S> Box<T, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }

        pub fn storage(&self) -> &S {
            &self.0
        }

        pub fn into_storage(self) -> S {
            self.0
        }
    }

    impl<T, S: rils_stdlib::storage::SlotNew<T>> Box<T, S> {
        /// Allocates a value on the heap.
        #[export_rils]
        #[rils_return(Self)]
        pub fn new(value: T) -> S::NewOutput<Self> {
            S::new(value, Self::with_storage)
        }
    }

    impl<T, S: rils_stdlib::storage::SlotIntoInner<T>> Box<T, S> {
        /// Consumes the box and returns its value.
        #[export_rils]
        #[rils_return(T)]
        pub fn into_inner(self) -> S::IntoInnerOutput {
            self.0.into_inner()
        }
    }

    #[rils_impl]
    impl<T> ::core::ops::Deref for Box<T> {
        type Target = T;

        /// Dereferences the box for reading.
        fn deref(&self) -> &T {
            &self.0
        }
    }

    #[rils_impl]
    impl<T> ::core::ops::DerefMut for Box<T> {
        /// Mutably dereferences the box for writing.
        fn deref_mut(&mut self) -> &mut T {
            &mut self.0
        }
    }

    impl<T> From<std::boxed::Box<T>> for Box<T> {
        fn from(value: std::boxed::Box<T>) -> Self {
            Self(value, std::marker::PhantomData)
        }
    }
}

#[decl_rils(core::format_error)]
mod formatting {
    /// An error produced while formatting a value.
    #[rils_struct]
    pub struct FormatError;
}

pub use boxed::Box;
pub use formatting::FormatError;

pub const NATIVE_LAYOUT_FORMAT_ERROR: rils_native::LayoutRegistration =
    rils_native::LayoutRegistration {
        matches: |ty| matches!(ty, rils_syntax::Type::Named { name, arguments } if name == "FormatError" && arguments.is_empty()),
        layout: |ty, _| {
            matches!(ty, rils_syntax::Type::Named { name, arguments } if name == "FormatError" && arguments.is_empty())
                .then(|| Ok(rils_value::DynamicLayout::of::<FormatError>(ty.clone())))
        },
    };
pub const NATIVE_COMPARISON_UNIT: rils_native::ComparisonRegistration =
    rils_native::ComparisonRegistration::of::<()>();
pub const NATIVE_COMPARISON_BOOL: rils_native::ComparisonRegistration =
    rils_native::ComparisonRegistration::of::<bool>();
pub const NATIVE_COMPARISON_CHAR: rils_native::ComparisonRegistration =
    rils_native::ComparisonRegistration::of::<char>();
