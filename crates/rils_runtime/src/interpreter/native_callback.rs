use super::*;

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
        if let Some(symbol) = Type::of_value(&receiver).and_then(|ty| {
            crate::runtime_builtins::native_owned_trait_symbol(&ty, trait_type, method)
        }) {
            arguments.insert(0, receiver);
            return self
                .call_native_owned_symbol(symbol, arguments, None, span, environment)
                .map(Some);
        }
        let definition = rils_execution::value::native_instance::value_definition(&receiver)
            .map_err(|message| RuntimeError::new(message, span))?;
        let methods = match &definition {
            Some(crate::value::Declaration::StructType(definition)) => &definition.trait_methods,
            Some(crate::value::Declaration::EnumType(definition)) => &definition.trait_methods,
            _ => return Ok(None),
        };
        let receiver_type = Type::of_value(&receiver);
        let template = receiver_type.as_ref().and_then(|target| {
            environment
                .borrow()
                .declaration_types()
                .trait_implementation_template(target, trait_type)
        });
        let trait_name = template.as_ref().unwrap_or(trait_type).to_string();
        let function = methods
            .borrow()
            .iter()
            .find(|(name, _)| crate::runtime_builtins::same_trait(name, &trait_name))
            .and_then(|(_, methods)| methods.get(method))
            .cloned();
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
        let definition = rils_execution::value::native_instance::value_definition(receiver)
            .map_err(|message| RuntimeError::new(message, span))?;
        let methods = match &definition {
            Some(crate::value::Declaration::StructType(definition)) => &definition.trait_methods,
            Some(crate::value::Declaration::EnumType(definition)) => &definition.trait_methods,
            _ => return Ok(None),
        };
        let target = rils_execution::runtime_type::receiver_type(receiver);
        let template = target.as_ref().and_then(|target| {
            self.globals
                .borrow()
                .declaration_types()
                .trait_implementation_template(target, trait_type)
        });
        let trait_name = template.as_ref().unwrap_or(trait_type).to_string();
        let function = methods
            .borrow()
            .iter()
            .find(|(name, _)| crate::runtime_builtins::same_trait(name, &trait_name))
            .and_then(|(_, methods)| methods.get(method))
            .cloned();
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
        let declarations =
            crate::runtime_builtins::NativeOwnedContext::from_environment(&self.globals.borrow());
        let services = crate::runtime_builtins::NativeServices {
            output: Some(self.output_handler.clone()),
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
                    RuntimeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            });
        }
        crate::runtime_builtins::call_native_symbol(symbol, arguments)
            .ok_or_else(|| {
                RuntimeError::new(format!("native method `{symbol}` is unavailable"), span)
            })?
            .map_err(|message| RuntimeError::new(message, span))
    }

    pub(super) fn call_native_owned_symbol(
        &mut self,
        symbol: &str,
        arguments: Vec<Value>,
        expected: Option<&Type>,
        span: Span,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let context =
            crate::runtime_builtins::NativeOwnedContext::from_environment(&environment.borrow());
        if crate::runtime_builtins::is_native_context_owned_symbol(symbol) {
            return crate::runtime_builtins::call_native_context_owned_symbol(
                symbol,
                arguments,
                &context,
                &mut |receiver, trait_name, method, arguments| {
                    self.invoke_context_trait(receiver, trait_name, method, arguments, span)
                },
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
