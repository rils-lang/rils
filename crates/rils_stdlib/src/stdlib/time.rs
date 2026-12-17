//! Temporal quantification (`core::time::Duration`) and host clock/sleep APIs (`std::time`).

use rils_stdlib_macros::decl_rils;
use rils_syntax::{
    Type,
    format::{FormatKind, FormatSpec},
};

pub mod context;

#[decl_rils(core::time)]
mod duration {
    /// A span of time, typically used for timeouts, intervals, and elapsed measurements.
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::time::Duration)]
    #[rils_impl(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Duration(std::time::Duration);

    #[rils_impl]
    impl Default for Duration {
        /// Returns a zero-length `Duration`.
        fn default() -> Self {
            Self(std::time::Duration::ZERO)
        }
    }

    #[rils_impl]
    impl ::core::ops::Add<Duration> for Duration {
        type Output = Self;

        /// Adds two durations together, failing if the result overflows `Duration`.
        #[rils_context(rils_stdlib::stdlib::time::context::duration_add)]
        fn add(self, rhs: Duration) -> Self {
            Self(self.0 + rhs.0)
        }
    }

    impl Duration {
        pub(crate) fn from_std(value: std::time::Duration) -> Self {
            Self(value)
        }

        pub(crate) fn inner(&self) -> std::time::Duration {
            self.0
        }

        /// Creates a new `Duration` from the specified number of whole seconds and additional
        /// nanoseconds. Fails if the normalized seconds overflow `u64`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_new)]
        pub fn new(secs: u64, nanos: u32) -> Self {
            Self(std::time::Duration::new(secs, nanos))
        }

        /// Returns a zero-length `Duration` (`0` seconds and `0` nanoseconds).
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_zero)]
        pub fn zero() -> Self {
            Self(std::time::Duration::ZERO)
        }

        /// Creates a new `Duration` from the specified number of whole seconds.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_from_secs)]
        pub fn from_secs(secs: u64) -> Self {
            Self(std::time::Duration::from_secs(secs))
        }

        /// Creates a new `Duration` from the specified number of milliseconds.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_from_millis)]
        pub fn from_millis(millis: u64) -> Self {
            Self(std::time::Duration::from_millis(millis))
        }

        /// Creates a new `Duration` from the specified number of microseconds.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_from_micros)]
        pub fn from_micros(micros: u64) -> Self {
            Self(std::time::Duration::from_micros(micros))
        }

        /// Creates a new `Duration` from the specified number of nanoseconds.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_from_nanos)]
        pub fn from_nanos(nanos: u64) -> Self {
            Self(std::time::Duration::from_nanos(nanos))
        }

        /// Creates a new `Duration` from the specified number of seconds represented as `f64`.
        /// Fails if `secs` is negative, `NaN`, infinite, or overflows `Duration`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_from_secs_f64)]
        pub fn from_secs_f64(secs: f64) -> Self {
            Self(std::time::Duration::from_secs_f64(secs))
        }

        /// Creates a new `Duration` from the specified number of seconds represented as `f32`.
        /// Fails if `secs` is negative, `NaN`, infinite, or overflows `Duration`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_from_secs_f32)]
        pub fn from_secs_f32(secs: f32) -> Self {
            Self(std::time::Duration::from_secs_f32(secs))
        }

        /// Returns `true` if this `Duration` spans no time.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_is_zero)]
        pub fn is_zero(&self) -> bool {
            self.0.is_zero()
        }

        /// Returns the number of whole seconds contained by this `Duration`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_as_secs)]
        pub fn as_secs(&self) -> u64 {
            self.0.as_secs()
        }

        /// Returns the fractional part of this `Duration`, in whole milliseconds.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_subsec_millis)]
        pub fn subsec_millis(&self) -> u32 {
            self.0.subsec_millis()
        }

        /// Returns the fractional part of this `Duration`, in whole microseconds.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_subsec_micros)]
        pub fn subsec_micros(&self) -> u32 {
            self.0.subsec_micros()
        }

        /// Returns the fractional part of this `Duration`, in nanoseconds.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_subsec_nanos)]
        pub fn subsec_nanos(&self) -> u32 {
            self.0.subsec_nanos()
        }

        /// Returns the total number of whole milliseconds contained by this `Duration`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_as_millis)]
        pub fn as_millis(&self) -> u128 {
            self.0.as_millis()
        }

        /// Returns the total number of whole microseconds contained by this `Duration`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_as_micros)]
        pub fn as_micros(&self) -> u128 {
            self.0.as_micros()
        }

        /// Returns the total number of nanoseconds contained by this `Duration`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_as_nanos)]
        pub fn as_nanos(&self) -> u128 {
            self.0.as_nanos()
        }

        /// Returns the number of seconds contained by this `Duration` as `f64`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_as_secs_f64)]
        pub fn as_secs_f64(&self) -> f64 {
            self.0.as_secs_f64()
        }

        /// Returns the number of seconds contained by this `Duration` as `f32`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_as_secs_f32)]
        pub fn as_secs_f32(&self) -> f32 {
            self.0.as_secs_f32()
        }

        /// Checked `Duration` addition. Returns `None` if overflow occurred.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_checked_add)]
        pub fn checked_add(&self, rhs: Duration) -> Option<Duration> {
            self.0.checked_add(rhs.0).map(Self)
        }

        /// Checked `Duration` subtraction. Returns `None` if the result would be negative.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_checked_sub)]
        pub fn checked_sub(&self, rhs: Duration) -> Option<Duration> {
            self.0.checked_sub(rhs.0).map(Self)
        }

        /// Checked `Duration` multiplication. Returns `None` if overflow occurred.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_checked_mul)]
        pub fn checked_mul(&self, rhs: u32) -> Option<Duration> {
            self.0.checked_mul(rhs).map(Self)
        }

        /// Checked `Duration` division. Returns `None` if `rhs == 0`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_checked_div)]
        pub fn checked_div(&self, rhs: u32) -> Option<Duration> {
            self.0.checked_div(rhs).map(Self)
        }

        /// Saturating `Duration` addition. Clamps at `Duration::MAX` on overflow.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_saturating_add)]
        pub fn saturating_add(&self, rhs: Duration) -> Duration {
            Self(self.0.saturating_add(rhs.0))
        }

        /// Saturating `Duration` subtraction. Clamps at zero on underflow.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_saturating_sub)]
        pub fn saturating_sub(&self, rhs: Duration) -> Duration {
            Self(self.0.saturating_sub(rhs.0))
        }

        /// Saturating `Duration` multiplication. Clamps at `Duration::MAX` on overflow.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::duration_saturating_mul)]
        pub fn saturating_mul(&self, rhs: u32) -> Duration {
            Self(self.0.saturating_mul(rhs))
        }
    }
}

#[decl_rils(std::time)]
mod instant {
    use super::Duration;

    /// A measurement of a monotonically nondecreasing clock, useful for measuring elapsed time.
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::time::Instant)]
    #[rils_impl(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Instant(std::time::Instant);

    impl Instant {
        pub(crate) fn from_std(value: std::time::Instant) -> Self {
            Self(value)
        }

        pub(crate) fn inner(&self) -> std::time::Instant {
            self.0
        }

        /// Returns an instant corresponding to "now".
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::instant_now)]
        pub fn now() -> Self {
            Self(std::time::Instant::now())
        }

        /// Returns the amount of time elapsed since this instant was created, or zero if the
        /// instant is in the future.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::instant_elapsed)]
        pub fn elapsed(&self) -> Duration {
            Duration::from_std(self.0.elapsed())
        }

        /// Returns the amount of time elapsed from another instant to this one, or zero if that
        /// instant is later than this one.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::instant_duration_since)]
        pub fn duration_since(&self, earlier: Self) -> Duration {
            Duration::from_std(self.0.saturating_duration_since(earlier.0))
        }

        /// Returns the amount of time elapsed from another instant to this one, or `None` if that
        /// instant is later than this one.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::instant_checked_duration_since)]
        pub fn checked_duration_since(&self, earlier: Self) -> Option<Duration> {
            self.0
                .checked_duration_since(earlier.0)
                .map(Duration::from_std)
        }

        /// Returns the amount of time elapsed from another instant to this one, or zero if that
        /// instant is later than this one.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::instant_saturating_duration_since)]
        pub fn saturating_duration_since(&self, earlier: Self) -> Duration {
            Duration::from_std(self.0.saturating_duration_since(earlier.0))
        }

        /// Returns `Some(t)` where `t` is `self + duration` if representable, or `None` otherwise.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::instant_checked_add)]
        pub fn checked_add(&self, duration: Duration) -> Option<Self> {
            self.0.checked_add(duration.inner()).map(Self)
        }

        /// Returns `Some(t)` where `t` is `self - duration` if representable, or `None` otherwise.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::instant_checked_sub)]
        pub fn checked_sub(&self, duration: Duration) -> Option<Self> {
            self.0.checked_sub(duration.inner()).map(Self)
        }
    }
}

#[decl_rils(std::time)]
mod system_time_error {
    use super::Duration;

    /// An error returned from `SystemTime::duration_since` or `SystemTime::elapsed` when the
    /// compared timestamp is later than `self`.
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::time::SystemTimeError)]
    #[rils_impl(Clone, Copy, PartialEq, Eq, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct SystemTimeError(std::time::Duration);

    impl SystemTimeError {
        pub(crate) fn from_std(error: std::time::SystemTimeError) -> Self {
            Self(error.duration())
        }

        pub(crate) fn inner_duration(&self) -> std::time::Duration {
            self.0
        }

        /// Returns the positive duration which represents how far forward the second system time
        /// was from the first.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::system_time_error_duration)]
        pub fn duration(&self) -> Duration {
            Duration::from_std(self.0)
        }
    }
}

#[decl_rils(std::time)]
mod system_time {
    use super::super::prelude::Result;
    use super::Duration;

    /// A measurement of the system clock, useful for talking to external entities like the file
    /// system or other processes.
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::time::SystemTime)]
    #[rils_impl(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct SystemTime(std::time::SystemTime);

    impl SystemTime {
        pub(crate) fn from_std(value: std::time::SystemTime) -> Self {
            Self(value)
        }

        pub(crate) fn inner(&self) -> std::time::SystemTime {
            self.0
        }

        /// Returns the system time corresponding to "now".
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::system_time_now)]
        pub fn now() -> Self {
            Self(std::time::SystemTime::now())
        }

        /// Returns an anchor in time corresponding to `1970-01-01 00:00:00 UTC`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::system_time_unix_epoch)]
        pub fn unix_epoch() -> Self {
            Self(std::time::UNIX_EPOCH)
        }

        /// Returns the amount of time elapsed from `earlier` to `self`, or `Err(SystemTimeError)`
        /// if `earlier` is later than `self`.
        #[export_rils]
        #[rils_return(Result<Duration, std::time::SystemTimeError>)]
        #[rils_context(rils_stdlib::stdlib::time::context::system_time_duration_since)]
        pub fn duration_since(
            &self,
            earlier: Self,
        ) -> Result<Duration, std::time::SystemTimeError> {
            match self.0.duration_since(earlier.0) {
                Ok(duration) => Result::Ok(Duration::from_std(duration)),
                Err(error) => Result::Err(error),
            }
        }

        /// Returns the difference from this system time to the current clock time.
        #[export_rils]
        #[rils_return(Result<Duration, std::time::SystemTimeError>)]
        #[rils_context(rils_stdlib::stdlib::time::context::system_time_elapsed)]
        pub fn elapsed(&self) -> Result<Duration, std::time::SystemTimeError> {
            match self.0.elapsed() {
                Ok(duration) => Result::Ok(Duration::from_std(duration)),
                Err(error) => Result::Err(error),
            }
        }

        /// Returns `Some(t)` where `t` is `self + duration` if representable, or `None` otherwise.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::system_time_checked_add)]
        pub fn checked_add(&self, duration: Duration) -> Option<Self> {
            self.0.checked_add(duration.inner()).map(Self)
        }

        /// Returns `Some(t)` where `t` is `self - duration` if representable, or `None` otherwise.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::time::context::system_time_checked_sub)]
        pub fn checked_sub(&self, duration: Duration) -> Option<Self> {
            self.0.checked_sub(duration.inner()).map(Self)
        }
    }
}

#[decl_rils(std::time)]
#[rils_context_entry(std::time::sleep, rils_stdlib::stdlib::time::context::sleep)]
mod native {}

pub use duration::Duration;
pub use instant::Instant;
pub use system_time::SystemTime;
pub use system_time_error::SystemTimeError;

fn is_duration(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty()
                && (name == "Duration"
                    || name == "core::time::Duration"
                    || name == "std::time::Duration")
    )
}

fn is_instant(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty() && (name == "Instant" || name == "std::time::Instant")
    )
}

fn is_system_time(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty() && (name == "SystemTime" || name == "std::time::SystemTime")
    )
}

fn is_system_time_error(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty()
                && (name == "SystemTimeError" || name == "std::time::SystemTimeError")
    )
}

pub(crate) fn handles_format(ty: &Type) -> bool {
    is_duration(ty) || is_instant(ty) || is_system_time(ty) || is_system_time_error(ty)
}

fn format_duration(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if spec.kind != FormatKind::Debug {
        return Err("unsupported format kind for Duration".into());
    }
    let value = view.with_rust::<Duration, _>(|duration| duration.inner())?;
    Ok(write!(formatter, "{value:?}"))
}

fn format_instant(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if spec.kind != FormatKind::Debug {
        return Err("unsupported format kind for Instant".into());
    }
    let value = view.with_rust::<Instant, _>(|instant| instant.inner())?;
    Ok(write!(formatter, "{value:?}"))
}

fn format_system_time(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if spec.kind != FormatKind::Debug {
        return Err("unsupported format kind for SystemTime".into());
    }
    let value = view.with_rust::<SystemTime, _>(|time| time.inner())?;
    Ok(write!(formatter, "{value:?}"))
}

fn format_system_time_error(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for SystemTimeError".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for SystemTimeError".into());
    }
    let duration = view.with_rust::<SystemTimeError, _>(|err| err.inner_duration())?;
    let rendered = match spec.kind {
        FormatKind::Display => "second time provided was later than self".to_owned(),
        FormatKind::Debug => format!("SystemTimeError({duration:?})"),
        _ => unreachable!(),
    };
    Ok(formatter.write_str(&rendered))
}

pub const NATIVE_EQUALITY_DURATION: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<Duration>();
pub const NATIVE_COMPARISON_DURATION: rils_native::ComparisonRegistration =
    rils_native::ComparisonRegistration::of::<Duration>();
pub const NATIVE_HASH_DURATION: rils_native::HashRegistration =
    rils_native::HashRegistration::of::<Duration>();
pub const NATIVE_FORMAT_DURATION: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| is_duration(layout.rils_type()),
        format_duration,
    )
    .with_capability(|ty, kind| (kind == FormatKind::Debug && is_duration(ty)).then(Vec::new));

pub const NATIVE_EQUALITY_INSTANT: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<Instant>();
pub const NATIVE_COMPARISON_INSTANT: rils_native::ComparisonRegistration =
    rils_native::ComparisonRegistration::of::<Instant>();
pub const NATIVE_HASH_INSTANT: rils_native::HashRegistration =
    rils_native::HashRegistration::of::<Instant>();
pub const NATIVE_FORMAT_INSTANT: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(|layout| is_instant(layout.rils_type()), format_instant)
        .with_capability(|ty, kind| (kind == FormatKind::Debug && is_instant(ty)).then(Vec::new));

pub const NATIVE_EQUALITY_SYSTEM_TIME: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<SystemTime>();
pub const NATIVE_COMPARISON_SYSTEM_TIME: rils_native::ComparisonRegistration =
    rils_native::ComparisonRegistration::of::<SystemTime>();
pub const NATIVE_HASH_SYSTEM_TIME: rils_native::HashRegistration =
    rils_native::HashRegistration::of::<SystemTime>();
pub const NATIVE_FORMAT_SYSTEM_TIME: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| is_system_time(layout.rils_type()),
        format_system_time,
    )
    .with_capability(|ty, kind| (kind == FormatKind::Debug && is_system_time(ty)).then(Vec::new));

pub const NATIVE_EQUALITY_SYSTEM_TIME_ERROR: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<SystemTimeError>();
pub const NATIVE_HASH_SYSTEM_TIME_ERROR: rils_native::HashRegistration =
    rils_native::HashRegistration::of::<SystemTimeError>();
pub const NATIVE_FORMAT_SYSTEM_TIME_ERROR: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| is_system_time_error(layout.rils_type()),
        format_system_time_error,
    )
    .with_capability(|ty, kind| {
        (matches!(kind, FormatKind::Display | FormatKind::Debug) && is_system_time_error(ty))
            .then(Vec::new)
    });
