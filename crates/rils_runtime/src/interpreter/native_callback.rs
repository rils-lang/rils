use super::*;

struct InterpreterCallbacks<'a> {
    interpreter: &'a mut Interpreter,
    environment: EnvironmentRef,
    span: Span,
}

impl crate::runtime_builtins::NativeCallbacks<RuntimeError> for InterpreterCallbacks<'_> {
    fn invoke(&mut self, callable: &Value, arguments: Vec<Value>) -> Result<Value, RuntimeError> {
        self.interpreter.call_owned(
            callable.clone(),
            arguments,
            self.span,
            self.environment.clone(),
        )
    }

    fn invoke_trait(
        &mut self,
        receiver: &Value,
        trait_type: &Type,
        method: &str,
        arguments: Vec<Value>,
    ) -> Result<Option<Value>, RuntimeError> {
        self.interpreter
            .invoke_context_trait(receiver, trait_type, method, arguments, self.span)
    }

    fn invoke_owned_trait(
        &mut self,
        receiver: Value,
        trait_type: &Type,
        method: &str,
        arguments: Vec<Value>,
    ) -> Result<Option<Value>, RuntimeError> {
        let target = Type::of_value(&receiver);
        if arguments.is_empty()
            && method == "into_iter"
            && let Type::Named { name, .. } = trait_type
            && rils_frontend::standard_library::builtin_trait_name(name) == Some("IntoIterator")
            && let Some(target) = target
        {
            let selector = Value::from_callable(Rc::new(TraitMethodSelector {
                target: Some(target),
                trait_name: Type::named("core::iter::IntoIterator"),
                method_name: "into_iter".into(),
                environment: self.environment.clone(),
            }));
            return self
                .interpreter
                .call_owned(
                    selector,
                    vec![receiver],
                    self.span,
                    self.environment.clone(),
                )
                .map(Some);
        }
        self.interpreter.invoke_owned_trait(
            receiver,
            trait_type,
            method,
            arguments,
            self.span,
            self.environment.clone(),
        )
    }
}

impl Interpreter {
    pub(super) fn invoke_owned_trait(
        &mut self,
        receiver: Value,
        trait_type: &Type,
        method: &str,
        mut arguments: Vec<Value>,
        span: Span,
        environment: EnvironmentRef,
    ) -> Result<Option<Value>, RuntimeError> {
        let target = Type::of_value(&receiver);
        let function = target.as_ref().and_then(|target| {
            environment
                .borrow()
                .source_trait_method(target, trait_type, method)
        });
        if function.is_none()
            && let Some(symbol) = target.as_ref().and_then(|ty| {
                crate::runtime_builtins::native_owned_trait_symbol(ty, trait_type, method)
            })
        {
            arguments.insert(0, receiver);
            return self
                .call_native_owned_symbol(symbol, arguments, None, span, environment)
                .map(Some);
        }
        let Some(function) = function else {
            return Ok(None);
        };
        arguments.insert(0, receiver);
        self.call_owned(Value::from_callable(function), arguments, span, environment)
            .map(Some)
    }
    pub(super) fn invoke_context_trait(
        &mut self,
        receiver: &Value,
        trait_type: &Type,
        method: &str,
        mut arguments: Vec<Value>,
        span: Span,
    ) -> Result<Option<Value>, RuntimeError> {
        let target = rils_execution::runtime_type::receiver_type(receiver);
        let function = target.as_ref().and_then(|target| {
            self.globals
                .borrow()
                .source_trait_method(target, trait_type, method)
        });
        let Some(function) = function else {
            return Ok(None);
        };
        arguments.insert(
            0,
            crate::runtime_builtins::receiver_reference(receiver)
                .map_err(|message| RuntimeError::new(message, span))?,
        );
        self.call(Value::from_callable(function), &arguments, span)
            .map(Some)
    }

    pub(super) fn call_native_symbol(
        &mut self,
        symbol: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, RuntimeError> {
        self.check_std_capability(symbol, span)?;
        let declarations =
            crate::runtime_builtins::NativeOwnedContext::from_environment(&self.globals.borrow());
        if crate::runtime_builtins::lazy_adapters::is_lazy_cursor_next_call(symbol, arguments) {
            let environment = self.globals.clone();
            let mut callbacks = InterpreterCallbacks {
                interpreter: self,
                environment,
                span,
            };
            return crate::runtime_builtins::lazy_adapters::advance_cursor_next(
                arguments,
                &declarations,
                &mut callbacks,
            )
            .map_err(|error| match error {
                crate::runtime_builtins::NativeCallError::Bridge(message) => {
                    RuntimeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            });
        }
        let services = crate::runtime_builtins::NativeServices {
            output: Some(self.output_handler.clone()),
            error_output: Some(self.error_output_handler.clone()),
            formatter: self.host_value_formatter.clone(),
        };
        if let Some(result) = crate::runtime_builtins::call_native_context_symbol_with_services(
            symbol,
            arguments,
            &declarations,
            services,
            &mut |receiver, trait_name, method, arguments| {
                self.invoke_context_trait(receiver, trait_name, method, arguments, span)
            },
        ) {
            return result.map_err(|error| match error {
                crate::runtime_builtins::NativeCallError::Bridge(message) => {
                    self.native_error(symbol, message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            });
        }
        crate::runtime_builtins::call_native_symbol(symbol, arguments)
            .ok_or_else(|| {
                RuntimeError::new(format!("native method `{symbol}` is unavailable"), span)
            })?
            .map_err(|message| self.native_error(symbol, message, span))
    }

    pub(super) fn lookup_map_slot(
        &mut self,
        is_hash_map: bool,
        owner: &Value,
        key: &Value,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Option<usize>, RuntimeError> {
        let declarations =
            crate::runtime_builtins::NativeOwnedContext::from_environment(&environment.borrow());
        crate::runtime_builtins::lookup_map_slot(
            is_hash_map,
            owner,
            key,
            &declarations,
            &mut |receiver, trait_name, method, arguments| {
                self.invoke_context_trait(receiver, trait_name, method, arguments, span)
            },
        )
        .map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                RuntimeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })
    }

    pub(super) fn call_native_owned_symbol(
        &mut self,
        symbol: &str,
        arguments: Vec<Value>,
        expected: Option<&Type>,
        span: Span,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        self.check_std_capability(symbol, span)?;
        let context =
            crate::runtime_builtins::NativeOwnedContext::from_environment(&environment.borrow());
        if crate::runtime_builtins::lazy_adapters::is_lazy_adapter_symbol(symbol) {
            let script_next_fn = arguments
                .first()
                .and_then(Type::of_value)
                .and_then(|target| {
                    environment.borrow().source_trait_method(
                        &target,
                        &Type::named("core::iter::Iterator"),
                        "next",
                    )
                })
                .map(Value::from_callable);
            let mut callbacks = InterpreterCallbacks {
                interpreter: self,
                environment,
                span,
            };
            return crate::runtime_builtins::lazy_adapters::construct_lazy_adapter_with_callbacks(
                symbol,
                arguments,
                &context,
                expected,
                script_next_fn,
                &mut callbacks,
            )
            .map_err(|error| match error {
                crate::runtime_builtins::NativeCallError::Bridge(message) => {
                    RuntimeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            });
        }
        if crate::runtime_builtins::lazy_adapters::is_iterator_consumer_symbol(symbol) {
            let script_next_fn = arguments
                .first()
                .and_then(Type::of_value)
                .and_then(|target| {
                    environment.borrow().source_trait_method(
                        &target,
                        &Type::named("core::iter::Iterator"),
                        "next",
                    )
                })
                .map(Value::from_callable);
            let mut callbacks = InterpreterCallbacks {
                interpreter: self,
                environment,
                span,
            };
            return crate::runtime_builtins::lazy_adapters::eval_iterator_consumer(
                symbol,
                arguments,
                &context,
                expected,
                script_next_fn,
                &mut callbacks,
            )
            .map_err(|error| match error {
                crate::runtime_builtins::NativeCallError::Bridge(message) => {
                    RuntimeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            });
        }
        if crate::runtime_builtins::is_native_context_owned_symbol(symbol) {
            let mut callbacks = InterpreterCallbacks {
                interpreter: self,
                environment,
                span,
            };
            return crate::runtime_builtins::call_native_context_owned_symbol_with_callbacks(
                symbol,
                arguments,
                &context,
                &mut callbacks,
            )
            .expect("context symbol was checked")
            .map_err(|error| match error {
                crate::runtime_builtins::NativeCallError::Bridge(message) => {
                    RuntimeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            });
        }
        let result = crate::runtime_builtins::call_native_symbol_with_callback(
            symbol,
            arguments,
            &context,
            expected,
            &mut |function, values| {
                self.call_owned(function.clone(), values, span, environment.clone())
            },
        )
        .ok_or_else(|| {
            RuntimeError::new(format!("native method `{symbol}` is unavailable"), span)
        })?;
        result.map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                RuntimeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })
    }
}
