//! Context-backed implementations of `std::process` functions and methods.

use std::io::{Read, Write};

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::{IntegerType, Type};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use super::{Child, Command, ExitStatus, PROCESS_ABORT_EXIT_CODE, encode_exit_error};
use crate::stdlib::{str_slice::context::with_text, string::String as RilsString};

fn io_error_type() -> Type {
    Type::named("std::io::Error")
}

fn io_error_kind_type() -> Type {
    Type::named("std::io::ErrorKind")
}

fn exit_status_type() -> Type {
    Type::named("std::process::ExitStatus")
}

fn output_type() -> Type {
    Type::named("std::process::Output")
}

fn child_type() -> Type {
    Type::named("std::process::Child")
}

fn vec_u8_type() -> Type {
    Type::Named {
        name: "Vec".into(),
        arguments: vec![Type::Integer(IntegerType::U8)],
    }
}

fn publish_unit<C: NativeCallContext>(context: &C) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<()>(Type::Unit),
        (),
    )?)
}

fn encode_string<C: NativeCallContext>(
    context: &C,
    value: std::string::String,
) -> Result<DynamicValue, C::Error> {
    Ok(DynamicValue::from_rust(
        context.layout(&Type::String)?,
        <RilsString as From<std::string::String>>::from(value),
    )?)
}

fn encode_vec_u8<C: NativeCallContext>(
    context: &C,
    bytes: Vec<u8>,
) -> Result<DynamicValue, C::Error> {
    let vec_layout = context.layout(&vec_u8_type())?;
    let byte_layout = DynamicLayout::copy_of::<u8>(Type::Integer(IntegerType::U8));
    let items = bytes
        .into_iter()
        .map(|byte| DynamicValue::from_rust(byte_layout.clone(), byte))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(DynamicValue::sequence(vec_layout, items)?)
}

fn io_error_kind_variant_index(kind: std::io::ErrorKind) -> usize {
    match kind {
        std::io::ErrorKind::NotFound => 0,
        std::io::ErrorKind::PermissionDenied => 1,
        std::io::ErrorKind::AlreadyExists => 2,
        std::io::ErrorKind::InvalidInput => 3,
        std::io::ErrorKind::InvalidData => 4,
        std::io::ErrorKind::TimedOut => 5,
        std::io::ErrorKind::Interrupted => 6,
        std::io::ErrorKind::UnexpectedEof => 7,
        std::io::ErrorKind::WriteZero => 8,
        _ => 9,
    }
}

pub(crate) fn encode_io_error<C: NativeCallContext>(
    context: &C,
    error: std::io::Error,
) -> Result<DynamicValue, C::Error> {
    let kind_layout = context.layout(&io_error_kind_type())?;
    let kind_index = io_error_kind_variant_index(error.kind());
    let kind_payload = DynamicValue::from_rust(DynamicLayout::copy_of::<()>(Type::Unit), ())?;
    let kind_value = DynamicValue::variant(kind_layout, kind_index, kind_payload)?;

    let message_value = encode_string(context, error.to_string())?;

    let path_layout = context.layout(&Type::Option(Box::new(Type::String)))?;
    let path_value = DynamicValue::none(path_layout)?;

    let error_layout = context.layout(&io_error_type())?;
    Ok(DynamicValue::record(
        error_layout,
        vec![kind_value, message_value, path_value],
    )?)
}

pub(crate) fn publish_io_result<C: NativeCallContext>(
    context: &C,
    ok_type: Type,
    result: std::io::Result<DynamicValue>,
) -> Result<C::Value, C::Error> {
    let result_layout =
        context.layout(&Type::Result(Box::new(ok_type), Box::new(io_error_type())))?;
    let encoded = match result {
        Ok(value) => DynamicValue::variant(result_layout, 0, value)?,
        Err(error) => {
            let err_value = encode_io_error(context, error)?;
            DynamicValue::variant(result_layout, 1, err_value)?
        }
    };
    context.publish(encoded)
}

fn encode_exit_status<C: NativeCallContext>(
    context: &C,
    status: std::process::ExitStatus,
) -> Result<DynamicValue, C::Error> {
    Ok(DynamicValue::from_rust(
        context.layout(&exit_status_type())?,
        ExitStatus::from_std(status),
    )?)
}

fn encode_output<C: NativeCallContext>(
    context: &C,
    output: std::process::Output,
) -> Result<DynamicValue, C::Error> {
    let status = encode_exit_status(context, output.status)?;
    let stdout = encode_vec_u8(context, output.stdout)?;
    let stderr = encode_vec_u8(context, output.stderr)?;
    let layout = context.layout(&output_type())?;
    Ok(DynamicValue::record(layout, vec![status, stdout, stderr])?)
}

fn read_text<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<std::string::String, C::Error> {
    context.read(value, |read| {
        with_text(&read, str::to_owned)
            .or_else(|_| {
                read.with_rust::<crate::stdlib::path::PathBuf, _>(|path| {
                    path.as_str_raw().to_owned()
                })
            })
            .map_err(|_| format!("{method} expects a string argument"))
    })
}

pub(crate) fn read_byte_slice<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<Vec<u8>, C::Error> {
    context.read(value, |read| {
        let NativeRead::View(view) = read else {
            return Err(format!("{method} expects a byte slice"));
        };
        let indexed = view.indexed()?;
        (0..indexed.len())
            .map(|index| {
                let item = indexed.item(index)?;
                item.with_rust::<u8, _>(|byte| *byte).or_else(|_| {
                    item.with_rust::<crate::stdlib::integer::Number<u8>, _>(|byte| *byte.as_ref())
                })
            })
            .collect::<Result<Vec<_>, _>>()
    })
}

fn read_stdio<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
) -> Result<std::process::Stdio, C::Error> {
    context.read(value, |read| {
        let NativeRead::View(view) = read else {
            return Err("expected std::process::Stdio".into());
        };
        match view.variant_index()? {
            0 => Ok(std::process::Stdio::inherit()),
            1 => Ok(std::process::Stdio::piped()),
            2 => Ok(std::process::Stdio::null()),
            _ => Err("invalid std::process::Stdio variant".into()),
        }
    })
}

fn read_i32<C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<i32, C::Error> {
    context.read(value, |read| {
        read.with_rust::<i32, _>(|value| *value)
            .or_else(|_| {
                read.with_rust::<crate::stdlib::integer::Number<i32>, _>(|value| *value.as_ref())
            })
            .map_err(|_| format!("{method} expects an i32 argument"))
    })
}

fn consumed_child_error() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "child process has already been consumed",
    )
}

pub fn exit<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [code] = arguments else {
        return Err("std::process::exit expects 1 argument".to_owned().into());
    };
    let code = read_i32(context, code, "std::process::exit")?;
    Err(encode_exit_error(code).into())
}

pub fn abort<C: NativeCallContext>(
    _context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    if !arguments.is_empty() {
        return Err("std::process::abort expects 0 arguments".to_owned().into());
    }
    Err(encode_exit_error(PROCESS_ABORT_EXIT_CODE).into())
}

pub fn exit_status_success<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("ExitStatus::success expects 1 argument".to_owned().into());
    };
    let success = context.read(receiver, |read| {
        read.with_rust::<ExitStatus, _>(|status| status.inner().success())
    })?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<bool>(Type::Bool),
        success,
    )?)
}

pub fn exit_status_code<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("ExitStatus::code expects 1 argument".to_owned().into());
    };
    let code = context.read(receiver, |read| {
        read.with_rust::<ExitStatus, _>(|status| status.inner().code())
    })?;
    let layout = context.layout(&Type::Option(Box::new(Type::Integer(IntegerType::I32))))?;
    let encoded = match code {
        Some(value) => {
            let item = DynamicValue::from_rust(
                DynamicLayout::copy_of::<i32>(Type::Integer(IntegerType::I32)),
                value,
            )?;
            DynamicValue::some(layout, item)?
        }
        None => DynamicValue::none(layout)?,
    };
    context.publish(encoded)
}

pub fn command_new<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [program] = arguments else {
        return Err("Command::new expects 1 argument".to_owned().into());
    };
    let program = read_text(context, program, "Command::new")?;
    let layout = context.layout(&Type::named("std::process::Command"))?;
    context.publish(DynamicValue::from_rust(
        layout,
        Command::from_program(program),
    )?)
}

pub fn command_arg<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, arg] = arguments else {
        return Err("Command::arg expects 2 arguments".to_owned().into());
    };
    let arg = read_text(context, arg, "Command::arg")?;
    context.with_mut::<Command, _>(receiver, |command| {
        command.inner_mut().arg(&arg);
    })?;
    context.mutable_reference(receiver)
}

pub fn command_args<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, args] = arguments else {
        return Err("Command::args expects 2 arguments".to_owned().into());
    };
    let (len, is_sequence) = context.read(args, |read| {
        let NativeRead::View(view) = read else {
            return Err("Command::args expects a slice of strings".into());
        };
        Ok((view.indexed()?.len(), view.layout()?.is_sequence()))
    })?;
    let mut collected = Vec::with_capacity(len);
    for index in 0..len {
        let step = if is_sequence {
            DynamicPathStep::Index(index)
        } else {
            DynamicPathStep::Field(index)
        };
        let item = context.project(args, step)?;
        collected.push(read_text(context, &item, "Command::args")?);
    }
    context.with_mut::<Command, _>(receiver, |command| {
        command.inner_mut().args(&collected);
    })?;
    context.mutable_reference(receiver)
}

pub fn command_current_dir<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, dir] = arguments else {
        return Err("Command::current_dir expects 2 arguments".to_owned().into());
    };
    let dir = read_text(context, dir, "Command::current_dir")?;
    context.with_mut::<Command, _>(receiver, |command| {
        command.inner_mut().current_dir(&dir);
    })?;
    context.mutable_reference(receiver)
}

pub fn command_env<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, key, value] = arguments else {
        return Err("Command::env expects 3 arguments".to_owned().into());
    };
    let key = read_text(context, key, "Command::env")?;
    let value = read_text(context, value, "Command::env")?;
    context.with_mut::<Command, _>(receiver, |command| {
        command.inner_mut().env(&key, &value);
    })?;
    context.mutable_reference(receiver)
}

pub fn command_env_remove<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, key] = arguments else {
        return Err("Command::env_remove expects 2 arguments".to_owned().into());
    };
    let key = read_text(context, key, "Command::env_remove")?;
    context.with_mut::<Command, _>(receiver, |command| {
        command.inner_mut().env_remove(&key);
    })?;
    context.mutable_reference(receiver)
}

pub fn command_env_clear<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Command::env_clear expects 1 argument".to_owned().into());
    };
    context.with_mut::<Command, _>(receiver, |command| {
        command.inner_mut().env_clear();
    })?;
    context.mutable_reference(receiver)
}

pub fn command_stdin<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, cfg] = arguments else {
        return Err("Command::stdin expects 2 arguments".to_owned().into());
    };
    let cfg = read_stdio(context, cfg)?;
    context.with_mut::<Command, _>(receiver, |command| {
        command.inner_mut().stdin(cfg);
    })?;
    context.mutable_reference(receiver)
}

pub fn command_stdout<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, cfg] = arguments else {
        return Err("Command::stdout expects 2 arguments".to_owned().into());
    };
    let cfg = read_stdio(context, cfg)?;
    context.with_mut::<Command, _>(receiver, |command| {
        command.inner_mut().stdout(cfg);
    })?;
    context.mutable_reference(receiver)
}

pub fn command_stderr<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, cfg] = arguments else {
        return Err("Command::stderr expects 2 arguments".to_owned().into());
    };
    let cfg = read_stdio(context, cfg)?;
    context.with_mut::<Command, _>(receiver, |command| {
        command.inner_mut().stderr(cfg);
    })?;
    context.mutable_reference(receiver)
}

pub fn command_get_program<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Command::get_program expects 1 argument".to_owned().into());
    };
    let program = context.read(receiver, |read| {
        read.with_rust::<Command, _>(|command| command.program().to_owned())
    })?;
    let encoded = encode_string(context, program)?;
    context.publish(encoded)
}

pub fn command_spawn<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Command::spawn expects 1 argument".to_owned().into());
    };
    let spawned =
        context.with_mut::<Command, _>(receiver, |command| command.inner_mut().spawn())?;
    let encoded = match spawned {
        Ok(child) => Ok(DynamicValue::from_rust(
            context.layout(&child_type())?,
            Child::from_std(child),
        )?),
        Err(error) => Err(error),
    };
    publish_io_result(context, child_type(), encoded)
}

pub fn command_status<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Command::status expects 1 argument".to_owned().into());
    };
    let status =
        context.with_mut::<Command, _>(receiver, |command| command.inner_mut().status())?;
    let encoded = match status {
        Ok(status) => Ok(encode_exit_status(context, status)?),
        Err(error) => Err(error),
    };
    publish_io_result(context, exit_status_type(), encoded)
}

pub fn command_output<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Command::output expects 1 argument".to_owned().into());
    };
    let output =
        context.with_mut::<Command, _>(receiver, |command| command.inner_mut().output())?;
    let encoded = match output {
        Ok(output) => Ok(encode_output(context, output)?),
        Err(error) => Err(error),
    };
    publish_io_result(context, output_type(), encoded)
}

pub fn child_id<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Child::id expects 1 argument".to_owned().into());
    };
    let id = context.read(receiver, |read| {
        read.with_rust::<Child, _>(Child::cached_id)
    })?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<u32>(Type::Integer(IntegerType::U32)),
        id,
    )?)
}

pub fn child_wait<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Child::wait expects 1 argument".to_owned().into());
    };
    let result = context.with_mut::<Child, _>(receiver, |child| match child.inner_mut() {
        Some(inner) => inner.wait(),
        None => Err(consumed_child_error()),
    })?;
    let encoded = match result {
        Ok(status) => Ok(encode_exit_status(context, status)?),
        Err(error) => Err(error),
    };
    publish_io_result(context, exit_status_type(), encoded)
}

pub fn child_try_wait<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Child::try_wait expects 1 argument".to_owned().into());
    };
    let result = context.with_mut::<Child, _>(receiver, |child| match child.inner_mut() {
        Some(inner) => inner.try_wait(),
        None => Err(consumed_child_error()),
    })?;
    let option_type = Type::Option(Box::new(exit_status_type()));
    let encoded = match result {
        Ok(status) => {
            let option_layout = context.layout(&option_type)?;
            let value = match status {
                Some(status) => {
                    let item = encode_exit_status(context, status)?;
                    DynamicValue::some(option_layout, item)?
                }
                None => DynamicValue::none(option_layout)?,
            };
            Ok(value)
        }
        Err(error) => Err(error),
    };
    publish_io_result(context, option_type, encoded)
}

pub fn child_wait_with_output<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Child::wait_with_output expects 1 argument"
            .to_owned()
            .into());
    };
    let taken = context.with_mut::<Child, _>(receiver, Child::take_inner)?;
    let result = match taken {
        Some(inner) => inner.wait_with_output(),
        None => Err(consumed_child_error()),
    };
    let encoded = match result {
        Ok(output) => Ok(encode_output(context, output)?),
        Err(error) => Err(error),
    };
    publish_io_result(context, output_type(), encoded)
}

pub fn child_kill<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Child::kill expects 1 argument".to_owned().into());
    };
    let result = context.with_mut::<Child, _>(receiver, |child| match child.inner_mut() {
        Some(inner) => inner.kill(),
        None => Err(consumed_child_error()),
    })?;
    let encoded = match result {
        Ok(()) => Ok(DynamicValue::from_rust(
            DynamicLayout::copy_of::<()>(Type::Unit),
            (),
        )?),
        Err(error) => Err(error),
    };
    publish_io_result(context, Type::Unit, encoded)
}

fn write_child_stdin_bytes<C: NativeCallContext>(
    context: &mut C,
    receiver: &C::Value,
    bytes: &[u8],
) -> Result<C::Value, C::Error> {
    let result = context.with_mut::<Child, _>(receiver, |child| match child.inner_mut() {
        Some(inner) => match inner.stdin.as_mut() {
            Some(stdin) => stdin.write_all(bytes).and_then(|()| stdin.flush()),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "child stdin is not piped or has already been closed",
            )),
        },
        None => Err(consumed_child_error()),
    })?;
    let encoded = match result {
        Ok(()) => Ok(DynamicValue::from_rust(
            DynamicLayout::copy_of::<()>(Type::Unit),
            (),
        )?),
        Err(error) => Err(error),
    };
    publish_io_result(context, Type::Unit, encoded)
}

pub fn child_write_stdin<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, bytes] = arguments else {
        return Err("Child::write_stdin expects 2 arguments".to_owned().into());
    };
    let bytes = read_byte_slice(context, bytes, "Child::write_stdin")?;
    write_child_stdin_bytes(context, receiver, &bytes)
}

pub fn child_write_stdin_str<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, text] = arguments else {
        return Err("Child::write_stdin_str expects 2 arguments"
            .to_owned()
            .into());
    };
    let text = read_text(context, text, "Child::write_stdin_str")?;
    write_child_stdin_bytes(context, receiver, text.as_bytes())
}

pub fn child_close_stdin<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Child::close_stdin expects 1 argument".to_owned().into());
    };
    context.with_mut::<Child, _>(receiver, |child| {
        if let Some(inner) = child.inner_mut() {
            let _ = inner.stdin.take();
        }
    })?;
    publish_unit(context)
}

pub fn child_read_stdout<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Child::read_stdout expects 1 argument".to_owned().into());
    };
    let result = context.with_mut::<Child, _>(receiver, |child| match child.inner_mut() {
        Some(inner) => match inner.stdout.as_mut() {
            Some(stdout) => {
                let mut buffer = Vec::new();
                stdout.read_to_end(&mut buffer).map(|_| buffer)
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "child stdout is not piped",
            )),
        },
        None => Err(consumed_child_error()),
    })?;
    let encoded = match result {
        Ok(bytes) => Ok(encode_vec_u8(context, bytes)?),
        Err(error) => Err(error),
    };
    publish_io_result(context, vec_u8_type(), encoded)
}

pub fn child_read_stderr<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("Child::read_stderr expects 1 argument".to_owned().into());
    };
    let result = context.with_mut::<Child, _>(receiver, |child| match child.inner_mut() {
        Some(inner) => match inner.stderr.as_mut() {
            Some(stderr) => {
                let mut buffer = Vec::new();
                stderr.read_to_end(&mut buffer).map(|_| buffer)
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "child stderr is not piped",
            )),
        },
        None => Err(consumed_child_error()),
    })?;
    let encoded = match result {
        Ok(bytes) => Ok(encode_vec_u8(context, bytes)?),
        Err(error) => Err(error),
    };
    publish_io_result(context, vec_u8_type(), encoded)
}
