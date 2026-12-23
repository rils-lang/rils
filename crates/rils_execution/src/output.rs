use std::rc::Rc;

use crate::Value;

pub type OutputHandler = dyn Fn(&str, bool) -> Result<(), String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostFormatKind {
    Display,
    Debug,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostFormatSpec {
    pub kind: HostFormatKind,
    pub alternate: bool,
    pub precision: Option<usize>,
}

pub type HostValueFormatter = dyn Fn(&Value, HostFormatSpec) -> Result<Option<String>, String>;

pub fn default_output_handler() -> Rc<OutputHandler> {
    Rc::new(rils_stdlib::stdlib::io::default_output)
}

pub fn default_error_output_handler() -> Rc<OutputHandler> {
    Rc::new(rils_stdlib::stdlib::io::default_error_output)
}
