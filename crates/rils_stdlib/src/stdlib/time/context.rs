//! Context-backed implementations of `core::time` and `std::time` methods and functions.

use rils_native::NativeCallContext;
use rils_syntax::{FloatType, IntegerType, Type};
use rils_value::{DynamicLayout, DynamicValue};

use super::{Duration, Instant, SystemTime, SystemTimeError};

const NANOS_PER_SEC: u64 = 1_000_000_000;

fn duration_type() -> Type {
    Type::named("Duration")
}

fn instant_type() -> Type {
    Type::named("std::time::Instant")
}

fn system_time_type() -> Type {
    Type::named("std::time::SystemTime")
}

fn system_time_error_type() -> Type {
    Type::named("std::time::SystemTimeError")
}

fn read_int<T: Copy + 'static, C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<T, C::Error> {
    context.read(value, |read| {
        read.with_rust::<T, _>(|v| *v)
            .or_else(|_| read.with_rust::<crate::stdlib::integer::Number<T>, _>(|v| *v.as_ref()))
            .map_err(|_| format!("{method} expects an integer argument"))
    })
}

fn read_f64<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<f64, C::Error> {
    context.read(value, |read| {
        read.with_rust::<f64, _>(|v| *v)
            .or_else(|_| read.with_rust::<crate::stdlib::float::Number<f64>, _>(|v| *v.as_ref()))
            .map_err(|_| format!("{method} expects an f64 argument"))
    })
}

fn read_f32<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<f32, C::Error> {
    context.read(value, |read| {
        read.with_rust::<f32, _>(|v| *v)
            .or_else(|_| read.with_rust::<crate::stdlib::float::Number<f32>, _>(|v| *v.as_ref()))
            .map_err(|_| format!("{method} expects an f32 argument"))
    })
}

fn read_duration<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<std::time::Duration, C::Error> {
    context.read(value, |read| {
        read.with_rust::<Duration, _>(Duration::inner)
            .map_err(|_| format!("{method} expects a Duration"))
    })
}

fn read_instant<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<std::time::Instant, C::Error> {
    context.read(value, |read| {
        read.with_rust::<Instant, _>(Instant::inner)
            .map_err(|_| format!("{method} expects a std::time::Instant"))
    })
}

fn read_system_time<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<std::time::SystemTime, C::Error> {
    context.read(value, |read| {
        read.with_rust::<SystemTime, _>(SystemTime::inner)
            .map_err(|_| format!("{method} expects a std::time::SystemTime"))
    })
}

fn encode_duration<C: NativeCallContext>(
    context: &C,
    value: std::time::Duration,
) -> Result<DynamicValue, C::Error> {
    Ok(DynamicValue::from_rust(
        context.layout(&duration_type())?,
        Duration::from_std(value),
    )?)
}

fn publish_duration<C: NativeCallContext>(
    context: &C,
    value: std::time::Duration,
) -> Result<C::Value, C::Error> {
    context.publish(encode_duration(context, value)?)
}

fn publish_option_duration<C: NativeCallContext>(
    context: &C,
    value: Option<std::time::Duration>,
) -> Result<C::Value, C::Error> {
    let layout = context.layout(&Type::Option(Box::new(duration_type())))?;
    let encoded = match value {
        Some(duration) => DynamicValue::some(layout, encode_duration(context, duration)?)?,
        None => DynamicValue::none(layout)?,
    };
    context.publish(encoded)
}

fn publish_instant<C: NativeCallContext>(
    context: &C,
    value: std::time::Instant,
) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        context.layout(&instant_type())?,
        Instant::from_std(value),
    )?)
}

fn publish_option_instant<C: NativeCallContext>(
    context: &C,
    value: Option<std::time::Instant>,
) -> Result<C::Value, C::Error> {
    let layout = context.layout(&Type::Option(Box::new(instant_type())))?;
    let encoded = match value {
        Some(instant) => {
            let item = DynamicValue::from_rust(
                context.layout(&instant_type())?,
                Instant::from_std(instant),
            )?;
            DynamicValue::some(layout, item)?
        }
        None => DynamicValue::none(layout)?,
    };
    context.publish(encoded)
}

fn publish_system_time<C: NativeCallContext>(
    context: &C,
    value: std::time::SystemTime,
) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        context.layout(&system_time_type())?,
        SystemTime::from_std(value),
    )?)
}

fn publish_option_system_time<C: NativeCallContext>(
    context: &C,
    value: Option<std::time::SystemTime>,
) -> Result<C::Value, C::Error> {
    let layout = context.layout(&Type::Option(Box::new(system_time_type())))?;
    let encoded = match value {
        Some(time) => {
            let item = DynamicValue::from_rust(
                context.layout(&system_time_type())?,
                SystemTime::from_std(time),
            )?;
            DynamicValue::some(layout, item)?
        }
        None => DynamicValue::none(layout)?,
    };
    context.publish(encoded)
}

fn publish_system_time_result<C: NativeCallContext>(
    context: &C,
    result: Result<std::time::Duration, std::time::SystemTimeError>,
) -> Result<C::Value, C::Error> {
    let layout = context.layout(&Type::Result(
        Box::new(duration_type()),
        Box::new(system_time_error_type()),
    ))?;
    let encoded = match result {
        Ok(duration) => DynamicValue::variant(layout, 0, encode_duration(context, duration)?)?,
        Err(error) => {
            let err_value = DynamicValue::from_rust(
                context.layout(&system_time_error_type())?,
                SystemTimeError::from_std(error),
            )?;
            DynamicValue::variant(layout, 1, err_value)?
        }
    };
    context.publish(encoded)
}

pub fn duration_new<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [secs, nanos] = arguments else {
        return Err("Duration::new expects 2 arguments".to_owned().into());
    };
    let secs = read_int::<u64, _>(context, secs, "Duration::new")?;
    let nanos = read_int::<u32, _>(context, nanos, "Duration::new")?;
    let extra_secs = u64::from(nanos) / NANOS_PER_SEC;
    let rem_nanos = (u64::from(nanos) % NANOS_PER_SEC) as u32;
    let total_secs = secs
        .checked_add(extra_secs)
        .ok_or_else(|| C::Error::from("overflow in Duration::new".to_owned()))?;
    publish_duration(context, std::time::Duration::new(total_secs, rem_nanos))
}

pub fn duration_zero<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    if !arguments.is_empty() {
        return Err("Duration::zero expects 0 arguments".to_owned().into());
    }
    publish_duration(context, std::time::Duration::ZERO)
}

pub fn duration_from_secs<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [secs] = arguments else {
        return Err("Duration::from_secs expects 1 argument".to_owned().into());
    };
    let secs = read_int::<u64, _>(context, secs, "Duration::from_secs")?;
    publish_duration(context, std::time::Duration::from_secs(secs))
}

pub fn duration_from_millis<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [millis] = arguments else {
        return Err("Duration::from_millis expects 1 argument".to_owned().into());
    };
    let millis = read_int::<u64, _>(context, millis, "Duration::from_millis")?;
    publish_duration(context, std::time::Duration::from_millis(millis))
}

pub fn duration_from_micros<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [micros] = arguments else {
        return Err("Duration::from_micros expects 1 argument".to_owned().into());
    };
    let micros = read_int::<u64, _>(context, micros, "Duration::from_micros")?;
    publish_duration(context, std::time::Duration::from_micros(micros))
}

pub fn duration_from_nanos<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [nanos] = arguments else {
        return Err("Duration::from_nanos expects 1 argument".to_owned().into());
    };
    let nanos = read_int::<u64, _>(context, nanos, "Duration::from_nanos")?;
    publish_duration(context, std::time::Duration::from_nanos(nanos))
}

pub fn duration_from_secs_f64<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [secs] = arguments else {
        return Err("Duration::from_secs_f64 expects 1 argument"
            .to_owned()
            .into());
    };
    let secs = read_f64(context, secs, "Duration::from_secs_f64")?;
    let duration = std::time::Duration::try_from_secs_f64(secs)
        .map_err(|error| C::Error::from(format!("Duration::from_secs_f64 failed: {error}")))?;
    publish_duration(context, duration)
}

pub fn duration_from_secs_f32<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [secs] = arguments else {
        return Err("Duration::from_secs_f32 expects 1 argument"
            .to_owned()
            .into());
    };
    let secs = read_f32(context, secs, "Duration::from_secs_f32")?;
    let duration = std::time::Duration::try_from_secs_f32(secs)
        .map_err(|error| C::Error::from(format!("Duration::from_secs_f32 failed: {error}")))?;
    publish_duration(context, duration)
}

pub fn duration_is_zero<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::is_zero expects 1 argument".to_owned().into());
    };
    let duration = read_duration(context, receiver, "Duration::is_zero")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<bool>(Type::Bool),
        duration.is_zero(),
    )?)
}

pub fn duration_as_secs<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::as_secs expects 1 argument".to_owned().into());
    };
    let duration = read_duration(context, receiver, "Duration::as_secs")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<u64>(Type::Integer(IntegerType::U64)),
        duration.as_secs(),
    )?)
}

pub fn duration_subsec_millis<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::subsec_millis expects 1 argument"
            .to_owned()
            .into());
    };
    let duration = read_duration(context, receiver, "Duration::subsec_millis")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<u32>(Type::Integer(IntegerType::U32)),
        duration.subsec_millis(),
    )?)
}

pub fn duration_subsec_micros<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::subsec_micros expects 1 argument"
            .to_owned()
            .into());
    };
    let duration = read_duration(context, receiver, "Duration::subsec_micros")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<u32>(Type::Integer(IntegerType::U32)),
        duration.subsec_micros(),
    )?)
}

pub fn duration_subsec_nanos<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::subsec_nanos expects 1 argument"
            .to_owned()
            .into());
    };
    let duration = read_duration(context, receiver, "Duration::subsec_nanos")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<u32>(Type::Integer(IntegerType::U32)),
        duration.subsec_nanos(),
    )?)
}

pub fn duration_as_millis<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::as_millis expects 1 argument".to_owned().into());
    };
    let duration = read_duration(context, receiver, "Duration::as_millis")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<u128>(Type::Integer(IntegerType::U128)),
        duration.as_millis(),
    )?)
}

pub fn duration_as_micros<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::as_micros expects 1 argument".to_owned().into());
    };
    let duration = read_duration(context, receiver, "Duration::as_micros")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<u128>(Type::Integer(IntegerType::U128)),
        duration.as_micros(),
    )?)
}

pub fn duration_as_nanos<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::as_nanos expects 1 argument".to_owned().into());
    };
    let duration = read_duration(context, receiver, "Duration::as_nanos")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<u128>(Type::Integer(IntegerType::U128)),
        duration.as_nanos(),
    )?)
}

pub fn duration_as_secs_f64<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::as_secs_f64 expects 1 argument".to_owned().into());
    };
    let duration = read_duration(context, receiver, "Duration::as_secs_f64")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<f64>(Type::Float(FloatType::F64)),
        duration.as_secs_f64(),
    )?)
}

pub fn duration_as_secs_f32<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Duration::as_secs_f32 expects 1 argument".to_owned().into());
    };
    let duration = read_duration(context, receiver, "Duration::as_secs_f32")?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<f32>(Type::Float(FloatType::F32)),
        duration.as_secs_f32(),
    )?)
}

pub fn duration_add<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [lhs, rhs] = arguments else {
        return Err("Duration::add expects 2 arguments".to_owned().into());
    };
    let lhs = read_duration(context, lhs, "Duration::add")?;
    let rhs = read_duration(context, rhs, "Duration::add")?;
    let sum = lhs
        .checked_add(rhs)
        .ok_or_else(|| C::Error::from("overflow when adding durations".to_owned()))?;
    publish_duration(context, sum)
}

pub fn duration_checked_add<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [lhs, rhs] = arguments else {
        return Err("Duration::checked_add expects 2 arguments"
            .to_owned()
            .into());
    };
    let lhs = read_duration(context, lhs, "Duration::checked_add")?;
    let rhs = read_duration(context, rhs, "Duration::checked_add")?;
    publish_option_duration(context, lhs.checked_add(rhs))
}

pub fn duration_checked_sub<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [lhs, rhs] = arguments else {
        return Err("Duration::checked_sub expects 2 arguments"
            .to_owned()
            .into());
    };
    let lhs = read_duration(context, lhs, "Duration::checked_sub")?;
    let rhs = read_duration(context, rhs, "Duration::checked_sub")?;
    publish_option_duration(context, lhs.checked_sub(rhs))
}

pub fn duration_checked_mul<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [lhs, rhs] = arguments else {
        return Err("Duration::checked_mul expects 2 arguments"
            .to_owned()
            .into());
    };
    let lhs = read_duration(context, lhs, "Duration::checked_mul")?;
    let rhs = read_int::<u32, _>(context, rhs, "Duration::checked_mul")?;
    publish_option_duration(context, lhs.checked_mul(rhs))
}

pub fn duration_checked_div<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [lhs, rhs] = arguments else {
        return Err("Duration::checked_div expects 2 arguments"
            .to_owned()
            .into());
    };
    let lhs = read_duration(context, lhs, "Duration::checked_div")?;
    let rhs = read_int::<u32, _>(context, rhs, "Duration::checked_div")?;
    publish_option_duration(context, lhs.checked_div(rhs))
}

pub fn duration_saturating_add<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [lhs, rhs] = arguments else {
        return Err("Duration::saturating_add expects 2 arguments"
            .to_owned()
            .into());
    };
    let lhs = read_duration(context, lhs, "Duration::saturating_add")?;
    let rhs = read_duration(context, rhs, "Duration::saturating_add")?;
    publish_duration(context, lhs.saturating_add(rhs))
}

pub fn duration_saturating_sub<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [lhs, rhs] = arguments else {
        return Err("Duration::saturating_sub expects 2 arguments"
            .to_owned()
            .into());
    };
    let lhs = read_duration(context, lhs, "Duration::saturating_sub")?;
    let rhs = read_duration(context, rhs, "Duration::saturating_sub")?;
    publish_duration(context, lhs.saturating_sub(rhs))
}

pub fn duration_saturating_mul<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [lhs, rhs] = arguments else {
        return Err("Duration::saturating_mul expects 2 arguments"
            .to_owned()
            .into());
    };
    let lhs = read_duration(context, lhs, "Duration::saturating_mul")?;
    let rhs = read_int::<u32, _>(context, rhs, "Duration::saturating_mul")?;
    publish_duration(context, lhs.saturating_mul(rhs))
}

pub fn instant_now<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    if !arguments.is_empty() {
        return Err("Instant::now expects 0 arguments".to_owned().into());
    }
    publish_instant(context, std::time::Instant::now())
}

pub fn instant_elapsed<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Instant::elapsed expects 1 argument".to_owned().into());
    };
    let instant = read_instant(context, receiver, "Instant::elapsed")?;
    publish_duration(context, instant.elapsed())
}

pub fn instant_duration_since<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, earlier] = arguments else {
        return Err("Instant::duration_since expects 2 arguments"
            .to_owned()
            .into());
    };
    let instant = read_instant(context, receiver, "Instant::duration_since")?;
    let earlier = read_instant(context, earlier, "Instant::duration_since")?;
    publish_duration(context, instant.saturating_duration_since(earlier))
}

pub fn instant_checked_duration_since<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, earlier] = arguments else {
        return Err("Instant::checked_duration_since expects 2 arguments"
            .to_owned()
            .into());
    };
    let instant = read_instant(context, receiver, "Instant::checked_duration_since")?;
    let earlier = read_instant(context, earlier, "Instant::checked_duration_since")?;
    publish_option_duration(context, instant.checked_duration_since(earlier))
}

pub fn instant_saturating_duration_since<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, earlier] = arguments else {
        return Err("Instant::saturating_duration_since expects 2 arguments"
            .to_owned()
            .into());
    };
    let instant = read_instant(context, receiver, "Instant::saturating_duration_since")?;
    let earlier = read_instant(context, earlier, "Instant::saturating_duration_since")?;
    publish_duration(context, instant.saturating_duration_since(earlier))
}

pub fn instant_checked_add<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, duration] = arguments else {
        return Err("Instant::checked_add expects 2 arguments".to_owned().into());
    };
    let instant = read_instant(context, receiver, "Instant::checked_add")?;
    let duration = read_duration(context, duration, "Instant::checked_add")?;
    publish_option_instant(context, instant.checked_add(duration))
}

pub fn instant_checked_sub<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, duration] = arguments else {
        return Err("Instant::checked_sub expects 2 arguments".to_owned().into());
    };
    let instant = read_instant(context, receiver, "Instant::checked_sub")?;
    let duration = read_duration(context, duration, "Instant::checked_sub")?;
    publish_option_instant(context, instant.checked_sub(duration))
}

pub fn system_time_error_duration<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("SystemTimeError::duration expects 1 argument"
            .to_owned()
            .into());
    };
    let duration = context.read(receiver, |read| {
        read.with_rust::<SystemTimeError, _>(SystemTimeError::inner_duration)
            .map_err(|_| "SystemTimeError::duration expects a SystemTimeError".into())
    })?;
    publish_duration(context, duration)
}

pub fn system_time_now<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    if !arguments.is_empty() {
        return Err("SystemTime::now expects 0 arguments".to_owned().into());
    }
    publish_system_time(context, std::time::SystemTime::now())
}

pub fn system_time_unix_epoch<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    if !arguments.is_empty() {
        return Err("SystemTime::unix_epoch expects 0 arguments"
            .to_owned()
            .into());
    }
    publish_system_time(context, std::time::UNIX_EPOCH)
}

pub fn system_time_duration_since<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, earlier] = arguments else {
        return Err("SystemTime::duration_since expects 2 arguments"
            .to_owned()
            .into());
    };
    let time = read_system_time(context, receiver, "SystemTime::duration_since")?;
    let earlier = read_system_time(context, earlier, "SystemTime::duration_since")?;
    publish_system_time_result(context, time.duration_since(earlier))
}

pub fn system_time_elapsed<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("SystemTime::elapsed expects 1 argument".to_owned().into());
    };
    let time = read_system_time(context, receiver, "SystemTime::elapsed")?;
    publish_system_time_result(context, time.elapsed())
}

pub fn system_time_checked_add<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, duration] = arguments else {
        return Err("SystemTime::checked_add expects 2 arguments"
            .to_owned()
            .into());
    };
    let time = read_system_time(context, receiver, "SystemTime::checked_add")?;
    let duration = read_duration(context, duration, "SystemTime::checked_add")?;
    publish_option_system_time(context, time.checked_add(duration))
}

pub fn system_time_checked_sub<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, duration] = arguments else {
        return Err("SystemTime::checked_sub expects 2 arguments"
            .to_owned()
            .into());
    };
    let time = read_system_time(context, receiver, "SystemTime::checked_sub")?;
    let duration = read_duration(context, duration, "SystemTime::checked_sub")?;
    publish_option_system_time(context, time.checked_sub(duration))
}

pub fn sleep<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [duration] = arguments else {
        return Err("std::time::sleep expects 1 argument".to_owned().into());
    };
    let duration = read_duration(context, duration, "std::time::sleep")?;
    std::thread::sleep(duration);
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<()>(Type::Unit),
        (),
    )?)
}
