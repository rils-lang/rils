use std::{error::Error, fmt};

use crate::source::{Span, format_diagnostic};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BytecodeError {
    pub message: String,
    pub span: Span,
    pub exit_code: Option<i32>,
}

impl BytecodeError {
    pub(super) fn new(message: impl Into<String>, span: Span) -> Self {
        let message = message.into();
        if let Some(code) = rils_execution::decode_exit_error(&message) {
            return Self::exit(code, span);
        }
        Self {
            message,
            span,
            exit_code: None,
        }
    }

    pub(super) fn exit(code: i32, span: Span) -> Self {
        Self {
            message: format!("process exited with status code {code}"),
            span,
            exit_code: Some(code),
        }
    }

    /// Returns the process exit status code when execution terminated via
    /// `std::process::exit` or `std::process::abort`.
    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }

    pub fn render(&self, source_name: &str, source: &str) -> String {
        format_diagnostic(
            source_name,
            source,
            self.span,
            &format!("bytecode error: {}", self.message),
        )
    }
}

impl fmt::Display for BytecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "bytecode error: {}", self.message)
    }
}

impl Error for BytecodeError {}
