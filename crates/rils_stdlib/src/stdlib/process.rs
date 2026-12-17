//! Process spawning, inspection, and control APIs (`std::process`).

use rils_stdlib_macros::decl_rils;
use rils_syntax::{
    Type,
    format::{FormatKind, FormatSpec},
};

pub mod context;

/// Internal error prefix used to propagate `std::process::exit(code)` / `abort()`
/// through native call boundaries without terminating the host process.
pub const PROCESS_EXIT_ERROR_PREFIX: &str = "\0rils_process_exit:";

/// Exit code emitted by `std::process::abort()` (matching Unix `SIGABRT` = `128 + 6`).
pub const PROCESS_ABORT_EXIT_CODE: i32 = 134;

/// Formats a structured process-exit error payload for runtime / VM interception.
pub fn encode_exit_error(code: i32) -> std::string::String {
    format!("{PROCESS_EXIT_ERROR_PREFIX}{code}")
}

/// Parses a structured process-exit error payload produced by [`encode_exit_error`].
pub fn decode_exit_error(message: &str) -> Option<i32> {
    message
        .strip_prefix(PROCESS_EXIT_ERROR_PREFIX)?
        .parse::<i32>()
        .ok()
}

#[decl_rils(std::process)]
mod stdio {
    /// Describes what to do with a standard I/O stream for a child process.
    #[rils_enum]
    #[rils_impl(Clone, Copy, PartialEq, Eq, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Stdio {
        /// The child inherits from the corresponding parent descriptor.
        Inherit,
        /// A new pipe should be arranged to connect the parent and child processes.
        Piped,
        /// This stream will be ignored (connected to the null device).
        Null,
    }

    #[rils_source_impl]
    impl std::process::Stdio {
        /// Returns a `Stdio` configuration that inherits the parent's descriptor.
        fn inherit() -> std::process::Stdio {
            std::process::Stdio::Inherit
        }

        /// Returns a `Stdio` configuration that creates a new pipe between parent and child.
        fn piped() -> std::process::Stdio {
            std::process::Stdio::Piped
        }

        /// Returns a `Stdio` configuration that discards or closes the stream.
        fn null() -> std::process::Stdio {
            std::process::Stdio::Null
        }
    }
}

#[decl_rils(std::process)]
mod exit_status {
    /// Describes the result of a process after it has terminated.
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::process::ExitStatus)]
    #[rils_impl(Clone, PartialEq, Eq, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ExitStatus(std::process::ExitStatus);

    impl std::hash::Hash for ExitStatus {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            self.0.success().hash(state);
            self.0.code().hash(state);
        }
    }

    impl ExitStatus {
        pub(crate) fn from_std(status: std::process::ExitStatus) -> Self {
            Self(status)
        }

        pub(crate) fn inner(&self) -> std::process::ExitStatus {
            self.0
        }

        /// Was termination successful? Signal termination is not considered a success,
        /// and success is defined as a zero exit status.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::process::context::exit_status_success)]
        pub fn success(&self) -> bool {
            self.0.success()
        }

        /// Returns the exit code of the process, if any.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::process::context::exit_status_code)]
        pub fn code(&self) -> Option<i32> {
            self.0.code()
        }
    }
}

#[decl_rils(std::process)]
mod output {
    /// The output of a finished child process.
    #[rils_struct]
    #[rils_impl(Clone, PartialEq, Eq)]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Output {
        /// The status (exit code) of the process.
        pub status: std::process::ExitStatus,
        /// The data that the process wrote to stdout.
        pub stdout: Vec<u8>,
        /// The data that the process wrote to stderr.
        pub stderr: Vec<u8>,
    }
}

#[decl_rils(std::process)]
mod command {
    use super::super::prelude::Result;

    /// A process builder, providing fine-grained control over how a new process should be spawned.
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::process::Command)]
    pub struct Command {
        program: std::string::String,
        inner: std::process::Command,
    }

    impl Command {
        pub(crate) fn from_program(program: std::string::String) -> Self {
            let inner = std::process::Command::new(&program);
            Self { program, inner }
        }

        pub(crate) fn program(&self) -> &str {
            &self.program
        }

        pub(crate) fn inner_mut(&mut self) -> &mut std::process::Command {
            &mut self.inner
        }

        /// Constructs a new `Command` for launching the program at path `program`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::process::context::command_new)]
        pub fn new(program: &str) -> Self {
            Self::from_program(program.to_owned())
        }

        /// Adds an argument to pass to the program.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::process::context::command_arg)]
        pub fn arg(&mut self, arg: &str) -> &mut Self {
            self.inner.arg(arg);
            self
        }

        /// Adds multiple arguments to pass to the program.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::process::context::command_args)]
        pub fn args(&mut self, args: &[&str]) -> &mut Self {
            self.inner.args(args);
            self
        }

        /// Sets the working directory for the child process.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::process::context::command_current_dir)]
        pub fn current_dir(&mut self, dir: &str) -> &mut Self {
            self.inner.current_dir(dir);
            self
        }

        /// Inserts or updates an explicit environment variable mapping.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::process::context::command_env)]
        pub fn env(&mut self, key: &str, value: &str) -> &mut Self {
            self.inner.env(key, value);
            self
        }

        /// Removes an explicitly set environment variable and prevents inheriting it from the parent.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::process::context::command_env_remove)]
        pub fn env_remove(&mut self, key: &str) -> &mut Self {
            self.inner.env_remove(key);
            self
        }

        /// Clears all explicitly set environment variables and prevents inheriting any from the parent.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::process::context::command_env_clear)]
        pub fn env_clear(&mut self) -> &mut Self {
            self.inner.env_clear();
            self
        }

        /// Configures the child process's standard input (`stdin`) handle.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::process::context::command_stdin)]
        pub fn stdin(&mut self, cfg: std::process::Stdio) -> &mut Self {
            self.inner.stdin(cfg);
            self
        }

        /// Configures the child process's standard output (`stdout`) handle.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::process::context::command_stdout)]
        pub fn stdout(&mut self, cfg: std::process::Stdio) -> &mut Self {
            self.inner.stdout(cfg);
            self
        }

        /// Configures the child process's standard error (`stderr`) handle.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::process::context::command_stderr)]
        pub fn stderr(&mut self, cfg: std::process::Stdio) -> &mut Self {
            self.inner.stderr(cfg);
            self
        }

        /// Returns the path to the program that was given to `Command::new`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::process::context::command_get_program)]
        pub fn get_program(&self) -> String {
            self.program.clone()
        }

        /// Executes the command as a child process, returning a handle to it.
        #[export_rils]
        #[rils_return(Result<std::process::Child, std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::command_spawn)]
        pub fn spawn(&mut self) -> Result<std::process::Child, std::io::Error> {
            match self.inner.spawn() {
                Ok(child) => Result::Ok(child),
                Err(error) => Result::Err(error),
            }
        }

        /// Executes a command as a child process, waiting for it to finish and collecting its status.
        #[export_rils]
        #[rils_return(Result<std::process::ExitStatus, std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::command_status)]
        pub fn status(&mut self) -> Result<std::process::ExitStatus, std::io::Error> {
            match self.inner.status() {
                Ok(status) => Result::Ok(status),
                Err(error) => Result::Err(error),
            }
        }

        /// Executes the command as a child process, waiting for it to finish and collecting all of its output.
        #[export_rils]
        #[rils_return(Result<std::process::Output, std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::command_output)]
        pub fn output(&mut self) -> Result<std::process::Output, std::io::Error> {
            match self.inner.output() {
                Ok(output) => Result::Ok(output),
                Err(error) => Result::Err(error),
            }
        }
    }
}

#[decl_rils(std::process)]
mod child {
    use super::super::prelude::Result;

    /// Representation of a running or exited child process.
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::process::Child)]
    pub struct Child {
        id: u32,
        inner: Option<std::process::Child>,
    }

    impl Child {
        pub(crate) fn from_std(child: std::process::Child) -> Self {
            let id = child.id();
            Self {
                id,
                inner: Some(child),
            }
        }

        pub(crate) fn cached_id(&self) -> u32 {
            self.id
        }

        pub(crate) fn inner_mut(&mut self) -> Option<&mut std::process::Child> {
            self.inner.as_mut()
        }

        pub(crate) fn take_inner(&mut self) -> Option<std::process::Child> {
            self.inner.take()
        }

        /// Returns the OS-assigned process identifier associated with this child.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::process::context::child_id)]
        pub fn id(&self) -> u32 {
            self.id
        }

        /// Waits for the child to exit completely, returning the status that it exited with.
        #[export_rils]
        #[rils_return(Result<std::process::ExitStatus, std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::child_wait)]
        pub fn wait(&mut self) -> Result<std::process::ExitStatus, std::io::Error> {
            match self.inner.as_mut() {
                Some(child) => match child.wait() {
                    Ok(status) => Result::Ok(status),
                    Err(error) => Result::Err(error),
                },
                None => Result::Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "child process has already been consumed",
                )),
            }
        }

        /// Attempts to collect the exit status of the child if it has already exited.
        #[export_rils]
        #[rils_return(Result<Option<std::process::ExitStatus>, std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::child_try_wait)]
        pub fn try_wait(&mut self) -> Result<Option<std::process::ExitStatus>, std::io::Error> {
            match self.inner.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(status) => Result::Ok(status),
                    Err(error) => Result::Err(error),
                },
                None => Result::Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "child process has already been consumed",
                )),
            }
        }

        /// Simultaneously waits for the child to exit and collects all remaining output on the
        /// stdout/stderr handles, returning an `Output` instance.
        #[export_rils]
        #[rils_return(Result<std::process::Output, std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::child_wait_with_output)]
        pub fn wait_with_output(mut self) -> Result<std::process::Output, std::io::Error> {
            match self.inner.take() {
                Some(child) => match child.wait_with_output() {
                    Ok(output) => Result::Ok(output),
                    Err(error) => Result::Err(error),
                },
                None => Result::Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "child process has already been consumed",
                )),
            }
        }

        /// Forces the child process to exit.
        #[export_rils]
        #[rils_return(Result<(), std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::child_kill)]
        pub fn kill(&mut self) -> Result<(), std::io::Error> {
            match self.inner.as_mut() {
                Some(child) => match child.kill() {
                    Ok(()) => Result::Ok(()),
                    Err(error) => Result::Err(error),
                },
                None => Result::Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "child process has already been consumed",
                )),
            }
        }

        /// Writes all `bytes` to the child's piped standard input and flushes it.
        #[export_rils]
        #[rils_return(Result<(), std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::child_write_stdin)]
        pub fn write_stdin(&mut self, bytes: &[u8]) -> Result<(), std::io::Error> {
            let _ = bytes;
            Result::Ok(())
        }

        /// Writes UTF-8 `text` to the child's piped standard input and flushes it.
        #[export_rils]
        #[rils_return(Result<(), std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::child_write_stdin_str)]
        pub fn write_stdin_str(&mut self, text: &str) -> Result<(), std::io::Error> {
            let _ = text;
            Result::Ok(())
        }

        /// Closes the child's piped standard input handle (sending EOF to the child).
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::process::context::child_close_stdin)]
        pub fn close_stdin(&mut self) {
            if let Some(child) = self.inner.as_mut() {
                let _ = child.stdin.take();
            }
        }

        /// Reads all remaining bytes from the child's piped standard output until EOF.
        #[export_rils]
        #[rils_return(Result<Vec<u8>, std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::child_read_stdout)]
        pub fn read_stdout(&mut self) -> Result<Vec<u8>, std::io::Error> {
            Result::Ok(Vec::new())
        }

        /// Reads all remaining bytes from the child's piped standard error until EOF.
        #[export_rils]
        #[rils_return(Result<Vec<u8>, std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::process::context::child_read_stderr)]
        pub fn read_stderr(&mut self) -> Result<Vec<u8>, std::io::Error> {
            Result::Ok(Vec::new())
        }
    }
}

#[decl_rils(std::process)]
#[rils_context_entry(std::process::exit, rils_stdlib::stdlib::process::context::exit)]
#[rils_context_entry(std::process::abort, rils_stdlib::stdlib::process::context::abort)]
mod native {
    /// Returns the OS-assigned process identifier associated with this process.
    #[rils_fn]
    pub fn id() -> u32 {
        std::process::id()
    }
}

pub use child::Child;
pub use command::Command;
pub use exit_status::ExitStatus;
pub use native::id;
pub use output::Output;
pub use stdio::Stdio;

impl crate::native::bridge::NativeOutput for std::process::ExitStatus {
    fn output_type() -> crate::Type {
        crate::Type::named("std::process::ExitStatus")
    }

    fn prepare(
        context: &impl crate::native::bridge::OutputContext,
    ) -> std::result::Result<crate::native::bridge::OutputPlan<Self>, std::string::String> {
        let layout = context.layout(&Self::output_type())?;
        Ok(crate::native::bridge::OutputPlan::new(
            layout,
            |value, layout| {
                rils_value::DynamicValue::from_rust(layout, ExitStatus::from_std(value))
            },
        ))
    }
}

fn is_exit_status(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty() && (name == "ExitStatus" || name == "std::process::ExitStatus")
    )
}

fn is_output(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty() && (name == "Output" || name == "std::process::Output")
    )
}

fn is_stdio(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty() && (name == "Stdio" || name == "std::process::Stdio")
    )
}

pub(crate) fn handles_format(ty: &Type) -> bool {
    is_exit_status(ty)
}

fn format_exit_status(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for ExitStatus".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for ExitStatus".into());
    }
    let status = view.with_rust::<ExitStatus, _>(|value| value.inner())?;
    let rendered = match spec.kind {
        FormatKind::Display => status.to_string(),
        FormatKind::Debug => format!("{status:?}"),
        _ => unreachable!(),
    };
    Ok(formatter.write_str(&rendered))
}

pub const NATIVE_EQUALITY_EXIT_STATUS: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<ExitStatus>();

pub const NATIVE_HASH_EXIT_STATUS: rils_native::HashRegistration =
    rils_native::HashRegistration::of::<ExitStatus>();

pub const NATIVE_FORMAT_EXIT_STATUS: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| is_exit_status(layout.rils_type()),
        format_exit_status,
    )
    .with_capability(|ty, kind| {
        ((matches!(kind, FormatKind::Display | FormatKind::Debug) && is_exit_status(ty))
            || (kind == FormatKind::Debug && (is_output(ty) || is_stdio(ty))))
        .then(Vec::new)
    });
