//! Declaration-driven installation and Rust call boundaries for host capabilities.
use std::rc::Rc;

use crate::{Value, environment::EnvironmentRef, value::HostFunction};
use rils_stdlib::native::bridge::{NativeBridge, NativeOutput};

mod declarations;

pub(crate) struct StandardBridge {
    context: crate::runtime_builtins::NativeOwnedContext,
}

impl NativeBridge for StandardBridge {
    type Value = Value;

    fn input<T: crate::RilsHostType + Clone>(&self, value: &Value) -> Result<T, String> {
        value.get_cloned::<T>()
    }

    fn output<T: NativeOutput>(&self, value: T) -> Result<Value, String> {
        let layout = self.context.layout(&T::output_type())?;
        let value = value.into_native(layout)?;
        crate::value::record_codec::NativeRecordCodec::with_definitions(
            &self.context.structs,
            &self.context.enums,
        )
        .from_native(value)
    }
}

pub(crate) fn with_native_bridge<R>(call: impl FnOnce(&StandardBridge) -> R) -> R {
    thread_local! {
        static BRIDGE: StandardBridge = StandardBridge { context: declarations::context() };
    }
    BRIDGE.with(call)
}

pub fn install(environment: &EnvironmentRef) {
    with_native_bridge(|bridge| {
        let mut environment = environment.borrow_mut();
        for definition in &bridge.context.structs {
            environment.define(
                &definition.name,
                crate::value::Declaration::StructType(definition.clone()),
                false,
                None,
            );
        }
        for definition in &bridge.context.enums {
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
                min_arity: arity.unwrap_or(0),
                max_arity: arity.unwrap_or(usize::MAX),
                signature: Some(signature),
                function: Rc::new(move |arguments| {
                    crate::runtime_builtins::call_native_symbol(symbol, arguments).ok_or_else(
                        || format!("declared host function `{symbol}` has no native bridge"),
                    )?
                }),
            });
            Some((declaration.path.into(), function))
        })
        .collect()
}
