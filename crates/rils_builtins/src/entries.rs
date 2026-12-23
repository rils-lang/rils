//! Call policies supplied by standard-library declarations.
use crate::{BUILTINS, BuiltinDeclaration};
use rils_syntax::macros::{BuiltinMacroKind, NativeMacroDefinition};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinMacroSignature {
    pub delimiters: (&'static str, &'static str),
    pub parameters: &'static [&'static str],
    pub separator: &'static str,
    pub return_type: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct BuiltinEntry {
    pub macro_definition: Option<NativeMacroDefinition>,
    pub macro_signatures: &'static [BuiltinMacroSignature],
    pub min_arity: usize,
    pub max_arity: usize,
    /// Format string position; subsequent arguments are borrowed for rendering.
    pub format: Option<usize>,
    pub output: bool,
}

pub fn macro_function(binding: &str) -> Option<&'static BuiltinDeclaration> {
    if binding.is_empty() {
        return None;
    }
    BUILTINS.iter().find(|item| {
        item.entry
            .and_then(|entry| entry.macro_definition)
            .is_some_and(|definition| definition.target == binding)
    })
}

pub fn macro_declaration(name: &str) -> Option<&'static BuiltinDeclaration> {
    BUILTINS.iter().find(|item| {
        item.entry
            .and_then(|entry| entry.macro_definition)
            .is_some_and(|definition| definition.name == name)
    })
}

pub fn call_entry(path: &str) -> Option<BuiltinEntry> {
    macro_function(path)
        .or_else(|| crate::builtin_function(path))?
        .entry
}

const MACRO_COUNT: usize = {
    let mut count = 0;
    let mut index = 0;
    while index < BUILTINS.len() {
        if let Some(entry) = BUILTINS[index].entry {
            if entry.macro_definition.is_some() {
                count += 1;
            }
        }
        index += 1;
    }
    count
};

pub const STANDARD_NATIVE_MACROS: &[NativeMacroDefinition] = &{
    let mut definitions = [NativeMacroDefinition {
        name: "",
        target: "",
        kind: BuiltinMacroKind::Forward,
        min_arity: 0,
        max_arity: usize::MAX,
        format: None,
    }; MACRO_COUNT];
    let mut index = 0;
    let mut output = 0;
    while index < BUILTINS.len() {
        if let Some(entry) = BUILTINS[index].entry {
            if let Some(definition) = entry.macro_definition {
                definitions[output] = definition;
                output += 1;
            }
        }
        index += 1;
    }
    definitions
};
