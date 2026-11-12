//! Declaration-driven installation and Rust call boundaries for host capabilities.
use std::rc::Rc;

use crate::{Value, environment::EnvironmentRef, value::HostFunction};
pub(crate) mod declarations;
pub(crate) use crate::runtime_builtins::output::with_native_bridge;

pub fn install(environment: &EnvironmentRef) {
    with_native_bridge(|bridge| {
        let mut environment = environment.borrow_mut();
        for definition in &bridge.declarations.structs {
            environment.define(
                &definition.name,
                crate::value::Declaration::StructType(definition.clone()),
                false,
                None,
            );
        }
        for definition in &bridge.declarations.enums {
            environment.define(
                &definition.name,
                crate::value::Declaration::EnumType(definition.clone()),
                false,
                None,
            );
        }
        for (name, function) in bytecode_host_functions() {
            environment.define(name, Value::from_callable(function), false, None);
        }
    });
}

/// Both backends obtain precisely the functions declared for host capabilities.
/// Building the table does not create an interpreter environment or modules.
pub fn bytecode_host_functions() -> Vec<(String, Rc<HostFunction>)> {
    rils_builtins::BUILTINS
        .iter()
        .filter_map(|declaration| {
            if declaration.kind != rils_builtins::BuiltinKind::Function
                || !matches!(declaration.backend, rils_builtins::BuiltinBackend::Host(_))
            {
                return None;
            }
            let symbol = declaration.path;
            let signature =
                rils_frontend::standard_library::standard_function_signature(declaration.path)
                    .expect("host function has a declared signature");
            let arity = signature.parameters.as_ref().map(Vec::len);
            let function = Rc::new(HostFunction {
                name: declaration.path.into(),
                min_arity: declaration
                    .entry
                    .map_or(arity.unwrap_or(0), |entry| entry.min_arity),
                max_arity: declaration
                    .entry
                    .map_or(arity.unwrap_or(usize::MAX), |entry| entry.max_arity),
                signature: Some(signature),
                function: Rc::new(move |arguments| {
                    if declaration.entry.is_some() {
                        return crate::runtime_builtins::call_native_symbol(symbol, &arguments)
                            .ok_or_else(|| format!("native entry `{symbol}` is unavailable"))?;
                    }
                    crate::runtime_builtins::call_native_owned_symbol(
                        symbol,
                        arguments,
                        &Default::default(),
                    )
                    .ok_or_else(|| {
                        format!("declared host function `{symbol}` has no native bridge")
                    })?
                }),
            });
            Some((declaration.path.into(), function))
        })
        .collect()
}
