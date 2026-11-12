use super::*;

#[derive(Clone, Copy)]
pub(super) enum CoreImport {
    Native(&'static str),
}

pub(super) fn core_imports() -> Vec<(&'static str, FunctionSignature)> {
    rils_builtins::BUILTINS
        .iter()
        .filter(|declaration| {
            declaration.kind == rils_builtins::BuiltinKind::Function
                && declaration.backend == rils_builtins::BuiltinBackend::Runtime
        })
        .map(|declaration| {
            (
                declaration.path,
                rils_frontend::standard_library::standard_function_signature(declaration.path)
                    .expect("runtime built-in function has a signature"),
            )
        })
        .collect()
}

pub(super) fn resolve_core_import(name: &str) -> Option<CoreImport> {
    let declaration = rils_builtins::builtin_function(name)?;
    let symbol = declaration
        .native_symbol
        .or_else(|| declaration.entry.map(|_| declaration.path))?;
    Some(CoreImport::Native(symbol))
}

pub(super) fn call_core_import(import: CoreImport, arguments: &[Value]) -> Result<Value, String> {
    match import {
        CoreImport::Native(symbol) => {
            crate::runtime_builtins::call_native_symbol(symbol, arguments)
                .ok_or_else(|| format!("native method `{symbol}` is unavailable"))?
        }
    }
}
