use super::*;

impl VirtualMachine<'_> {
    fn callback_function(
        &self,
        implementation: &BytecodeTraitImplementation,
        method: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Option<usize>, BytecodeError> {
        if let Some(function) = implementation.methods.get(method) {
            return Ok(Some(*function));
        }
        let mut matches = implementation
            .generic_methods
            .iter()
            .filter(|(name, function)| {
                let callee = &self.module.functions[*function];
                name == method
                    && callee.parameter_count == arguments.len() + 1
                    && callee
                        .parameter_types
                        .iter()
                        .skip(1)
                        .zip(arguments)
                        .all(|(ty, value)| ty.as_ref().is_some_and(|ty| ty.accepts(value)))
            });
        let first = matches.next().map(|(_, function)| *function);
        if matches.next().is_some() {
            return Err(BytecodeError::new("ambiguous generic trait callback", span));
        }
        if first.is_none()
            && implementation
                .generic_methods
                .iter()
                .any(|(name, _)| name == method)
        {
            return Err(BytecodeError::new(
                "no compiled generic trait callback matches the arguments",
                span,
            ));
        }
        Ok(first)
    }
    pub(super) fn invoke_owned_trait(
        &mut self,
        receiver: Value,
        trait_type: &Type,
        method: &str,
        mut arguments: Vec<Value>,
        span: Span,
    ) -> Result<Option<Value>, BytecodeError> {
        let Some(ty) = Type::of_value(&receiver) else {
            return Ok(None);
        };
        let trait_name = trait_type.to_string();
        let target = match &ty {
            Type::Named { name, .. } => name.clone(),
            ty => ty.to_string(),
        };
        let implementation = self
            .module
            .trait_implementations
            .iter()
            .find(|implementation| {
                (implementation.target == ty.to_string() || implementation.target == target)
                    && crate::runtime_builtins::same_trait(&implementation.trait_name, &trait_name)
            });
        let function = match implementation {
            Some(implementation) => {
                self.callback_function(implementation, method, &arguments, span)?
            }
            None => None,
        };
        if function.is_none()
            && let Some(symbol) =
                crate::runtime_builtins::native_owned_trait_symbol(&ty, trait_type, method)
        {
            arguments.insert(0, receiver);
            return self
                .call_native_owned_symbol(symbol, arguments, None, span)
                .map(Some);
        }
        let Some(function) = function else {
            return Ok(None);
        };
        arguments.insert(0, receiver);
        let callee = &self.module.functions[function];
        let callable = Value::from_callable(Rc::new(crate::value::BytecodeFunctionValue {
            capability: callee.capability,
            invocation: Default::default(),
            function,
            name: callee.name.clone(),
            parameter_count: callee.parameter_count,
            signature: returns::callable_signature(callee, &[]),
            captures: Vec::new(),
            bound_arguments: Vec::new(),
            type_bindings: HashMap::new(),
        }));
        self.invoke_native_callback(&callable, arguments, span)
            .map(Some)
    }
    pub(in crate::image) fn invoke_context_trait(
        &mut self,
        receiver: &Value,
        trait_type: &Type,
        method: &str,
        mut arguments: Vec<Value>,
        span: Span,
    ) -> Result<Option<Value>, BytecodeError> {
        let Some(ty) = rils_execution::runtime_type::receiver_type(receiver) else {
            return Ok(None);
        };
        let target = match &ty {
            Type::Named { name, .. } => name.clone(),
            ty => ty.to_string(),
        };
        let trait_name = trait_type.to_string();
        let implementation = self
            .module
            .trait_implementations
            .iter()
            .find(|implementation| {
                (implementation.target == ty.to_string() || implementation.target == target)
                    && crate::runtime_builtins::same_trait(&implementation.trait_name, &trait_name)
            });
        let function = match implementation {
            Some(implementation) => {
                self.callback_function(implementation, method, &arguments, span)?
            }
            None => None,
        };
        let Some(function) = function else {
            return Ok(None);
        };
        arguments.insert(
            0,
            crate::runtime_builtins::receiver_reference(receiver)
                .map_err(|message| BytecodeError::new(message, span))?,
        );
        let callee = &self.module.functions[function];
        let callable = Value::from_callable(Rc::new(crate::value::BytecodeFunctionValue {
            capability: callee.capability,
            invocation: Default::default(),
            function,
            name: callee.name.clone(),
            parameter_count: callee.parameter_count,
            signature: returns::callable_signature(callee, &[]),
            captures: Vec::new(),
            bound_arguments: Vec::new(),
            type_bindings: HashMap::new(),
        }));
        self.invoke_native_callback(&callable, arguments, span)
            .map(Some)
    }

    pub(super) fn invoke_import(
        &mut self,
        import: usize,
        arguments: Vec<Value>,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let binding = self.imports[import].clone();
        let value = if let Some((symbol, mut services)) = binding.context {
            services.formatter = self.host_value_formatter.clone();
            let context = self.native_context.clone();
            crate::runtime_builtins::call_native_context_symbol_with_services(
                symbol,
                &arguments,
                &context,
                services,
                &mut |receiver, trait_name, method, arguments| {
                    self.invoke_context_trait(receiver, trait_name, method, arguments, span)
                },
            )
            .ok_or_else(|| {
                BytecodeError::new(format!("native entry `{symbol}` is unavailable"), span)
            })?
            .map_err(|error| match error {
                crate::runtime_builtins::NativeCallError::Bridge(message) => {
                    BytecodeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            })?
        } else {
            (binding.function)(arguments).map_err(|message| BytecodeError::new(message, span))?
        };
        Ok(value)
    }

    pub(super) fn call_native_symbol(
        &mut self,
        symbol: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let declarations = self.native_context.clone();
        let services = crate::runtime_builtins::NativeServices {
            output: None,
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
                    BytecodeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            });
        }
        crate::runtime_builtins::call_native_symbol(symbol, arguments)
            .ok_or_else(|| {
                BytecodeError::new(format!("native method `{symbol}` is unavailable"), span)
            })?
            .map_err(|message| BytecodeError::new(message, span))
    }

    pub(super) fn call_native_owned_symbol(
        &mut self,
        symbol: &str,
        arguments: Vec<Value>,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let context = self.native_context.clone();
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
                    BytecodeError::new(message, span)
                }
                crate::runtime_builtins::NativeCallError::Callback(error) => error,
            });
        }
        let result = crate::runtime_builtins::call_native_symbol_with_callback(
            symbol,
            arguments,
            &context,
            expected,
            &mut |function, values| self.invoke_native_callback(function, values, span),
        )
        .ok_or_else(|| {
            BytecodeError::new(format!("native method `{symbol}` is unavailable"), span)
        })?;
        result.map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                BytecodeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })
    }

    fn invoke_native_callback(
        &mut self,
        function: &Value,
        arguments: Vec<Value>,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let Some(function) = function.as_callable::<crate::value::BytecodeFunctionValue>() else {
            return Err(BytecodeError::new(
                format!("{} is not callable", function.type_name()),
                span,
            ));
        };
        if arguments.len() != function.parameter_count {
            return Err(BytecodeError::new(
                format!(
                    "function `{}` expects {} arguments, found {}",
                    function.name,
                    function.parameter_count,
                    arguments.len()
                ),
                span,
            ));
        }
        self.ensure_call_capacity(span)?;
        let callee = &self.module.functions[function.function];
        if function.captures.len() != callee.capture_count
            || function.bound_arguments.len() + arguments.len() != callee.parameter_count
        {
            return Err(BytecodeError::new(
                "closure environment does not match function layout",
                span,
            ));
        }
        let mut call_arguments = function.bound_arguments.clone();
        call_arguments.extend(arguments);
        returns::check_callable_arguments(callee, &call_arguments, span)?;
        function
            .invocation
            .begin(crate::value::callable::CallTarget::capability(
                function.as_ref(),
            ))
            .map_err(|message| BytecodeError::new(message, span))?;
        let mut locals = new_local_storage(callee);
        let mut type_bindings = function.type_bindings.clone();
        type_bindings.extend(returns::resolve_type_bindings(
            callee,
            call_arguments.iter(),
        ));
        let return_type = callee
            .return_type
            .as_ref()
            .map(|ty| ty.substitute(&type_bindings));
        for (local, capture) in locals.iter_mut().zip(&function.captures) {
            *local = capture.clone();
        }
        for (local, argument) in locals.iter().skip(callee.capture_count).zip(call_arguments) {
            local.borrow_mut().initialize(argument);
        }
        let active_depth = self.frames.len() - usize::from(self.root_is_module_entry);
        let mut nested = VirtualMachine {
            record_layouts: RefCell::default(),
            field_lookups: RefCell::default(),
            constructors: HashMap::new(),
            module_slots: self.module_slots.clone(),
            module: self.module,
            linked_types: std::borrow::Cow::Borrowed(&self.linked_types),
            imports: self.imports.clone(),
            host_value_formatter: self.host_value_formatter.clone(),
            native_context: self.native_context.clone(),
            frames: vec![Frame {
                function: function.function,
                registers: vec![None; callee.register_count],
                locals,
                instruction: 0,
                return_action: ReturnAction::Complete,
                return_type,
                type_bindings,
            }],
            steps: self.steps,
            max_steps: self.max_steps,
            max_call_depth: self.max_call_depth - active_depth,
            root_is_module_entry: false,
        };
        let result = nested.execute();
        self.steps = nested.steps;
        result
    }

    pub(super) fn iterator_methods(&self, value: &Value) -> Option<BytecodeIteratorMethods> {
        let ty = Type::of_value(value)?;
        let name = match &ty {
            Type::Named { name, .. } => name,
            _ => return None,
        };
        self.module
            .iterators
            .get(&ty.to_string())
            .or_else(|| self.module.iterators.get(name))
            .cloned()
    }

    pub(super) fn script_iterator(&self, value: Value, span: Span) -> Result<Value, BytecodeError> {
        // Conversion has already executed the selected IntoIterator method.
        // Native next implementations retain their cached cursor hot path.
        if rils_execution::value::native_ops::is_iterator(&value) {
            return Ok(value);
        }
        let methods = self.iterator_methods(&value).ok_or_else(|| {
            BytecodeError::new(
                format!("{} does not implement Iterator", value.type_name()),
                span,
            )
        })?;
        let next_function = methods.next.ok_or_else(|| {
            BytecodeError::new(
                format!("{} does not implement Iterator", value.type_name()),
                span,
            )
        })?;
        let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
        storage.borrow_mut().initialize(value);
        Ok(Value::from_bytecode_iterator(BytecodeIteratorValue {
            storage,
            next_function,
        }))
    }

    pub(super) fn push_script_call(
        &mut self,
        function: usize,
        arguments: Vec<Value>,
        return_action: ReturnAction,
        span: Span,
    ) -> Result<(), BytecodeError> {
        self.ensure_call_capacity(span)?;
        let callee = &self.module.functions[function];
        if callee.capture_count != 0 || callee.parameter_count != arguments.len() {
            return Err(BytecodeError::new("invalid iterator method layout", span));
        }
        let locals = new_local_storage(callee);
        let type_bindings = returns::resolve_type_bindings(callee, arguments.iter());
        let return_type = callee
            .return_type
            .as_ref()
            .map(|ty| ty.substitute(&type_bindings));
        for (local, argument) in locals.iter().zip(arguments) {
            local.borrow_mut().initialize(argument);
        }
        self.frames.push(Frame {
            function,
            registers: vec![None; callee.register_count],
            locals,
            instruction: 0,
            return_action,
            return_type,
            type_bindings,
        });
        Ok(())
    }

    pub(super) fn ensure_call_capacity(&self, span: Span) -> Result<(), BytecodeError> {
        let call_depth = self.frames.len() - usize::from(self.root_is_module_entry);
        if call_depth >= self.max_call_depth {
            return Err(BytecodeError::new(
                format!(
                    "call stack exceeded the {} frame limit",
                    self.max_call_depth
                ),
                span,
            ));
        }
        Ok(())
    }

    pub(super) fn finish_return(
        &mut self,
        value: Value,
        span: Span,
    ) -> Result<Option<Value>, BytecodeError> {
        let frame = self.frames.pop().expect("return has an active frame");
        let value = if let Some(expected) = frame.return_type {
            self.native_context
                .storage()
                .apply_declared(value, &expected)
                .map_err(|message| BytecodeError::new(message, span))?
        } else {
            value
        };
        match frame.return_action {
            ReturnAction::Complete => Ok(Some(value)),
            ReturnAction::Register(destination) => {
                self.frame_mut().registers[destination] = Some(value);
                Ok(None)
            }
            ReturnAction::IntoIterator { destination } => {
                let iterator = self.script_iterator(value, span)?;
                self.frame_mut().registers[destination] = Some(iterator);
                Ok(None)
            }
            ReturnAction::IteratorNext {
                destination,
                some_target,
                none_target,
            } => {
                let value = crate::value::dynamic_option::take_owned_with_definitions(
                    value,
                    &self.native_context.structs,
                    &self.native_context.enums,
                )
                .map_err(|message| BytecodeError::new(message, span))?;
                if let Some(value) = value {
                    self.frame_mut().registers[destination] = Some(value);
                    self.frame_mut().instruction = some_target;
                } else {
                    self.frame_mut().instruction = none_target;
                }
                Ok(None)
            }
        }
    }
}
