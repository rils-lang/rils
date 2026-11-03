use super::*;

mod calls;
mod ordering;
mod places;
mod records;
mod returns;
mod setup;
mod storage;
mod unary;

pub(super) struct Frame {
    function: usize,
    registers: Vec<Option<Value>>,
    locals: Vec<StorageRef>,
    instruction: usize,
    return_action: ReturnAction,
    return_type: Option<Type>,
    type_bindings: HashMap<String, Type>,
}

enum ReturnAction {
    Complete,
    Register(usize),
    IntoIterator {
        destination: usize,
    },
    IteratorNext {
        destination: usize,
        some_target: usize,
        none_target: usize,
    },
}

pub(super) struct VirtualMachine<'a> {
    pub(super) module: &'a BytecodeModule,
    pub(super) imports: Vec<Rc<BytecodeHostHandler>>,
    pub(super) host_value_formatter: Option<Rc<crate::HostValueFormatter>>,
    pub(super) native_context: crate::runtime_builtins::NativeOwnedContext,
    pub(super) frames: Vec<Frame>,
    pub(super) steps: usize,
    pub(super) max_steps: usize,
    pub(super) max_call_depth: usize,
    root_is_module_entry: bool,
}

impl<'a> VirtualMachine<'a> {
    pub(super) fn execute(&mut self) -> Result<Value, BytecodeError> {
        loop {
            let frame = self.frames.last().expect("VM always has an active frame");
            let function = &self.module.functions[frame.function];
            let instruction = function
                .instructions
                .get(frame.instruction)
                .ok_or_else(|| {
                    BytecodeError::new(
                        format!(
                            "instruction pointer is out of bounds in `{}`",
                            function.name
                        ),
                        function.span,
                    )
                })?;
            let instruction = instruction.clone();
            self.steps += 1;
            if self.steps > self.max_steps {
                return Err(BytecodeError::new(
                    format!(
                        "execution exceeded the {limit} step limit",
                        limit = self.max_steps
                    ),
                    instruction.span,
                ));
            }
            self.frame_mut().instruction += 1;
            match instruction.instruction {
                Instruction::LoadConstant {
                    destination,
                    constant,
                } => {
                    let function = self.current_function();
                    let value = function.constants[constant].value();
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::LoadFunction {
                    destination,
                    function,
                } => {
                    let callee = &self.module.functions[function];
                    self.frame_mut().registers[destination] =
                        Some(Value::from_callable(Rc::new(BytecodeFunctionValue {
                            function,
                            name: callee.name.clone(),
                            parameter_count: callee.parameter_count,
                            signature: returns::callable_signature(callee, &[]),
                            captures: Vec::new(),
                            bound_arguments: Vec::new(),
                            type_bindings: HashMap::new(),
                        })));
                }
                Instruction::BindMethod {
                    destination,
                    function,
                    receiver,
                } => {
                    let receiver = self.take_register(receiver, instruction.span)?;
                    let callee = &self.module.functions[function];
                    self.frame_mut().registers[destination] =
                        Some(Value::from_callable(Rc::new(BytecodeFunctionValue {
                            function,
                            name: callee.name.clone(),
                            parameter_count: callee.parameter_count - 1,
                            signature: returns::callable_signature(
                                callee,
                                std::slice::from_ref(&receiver),
                            ),
                            captures: Vec::new(),
                            bound_arguments: vec![receiver],
                            type_bindings: HashMap::new(),
                        })));
                }
                Instruction::BorrowTemporary {
                    destination,
                    source,
                    mutable,
                } => {
                    let value = self.take_register(source, instruction.span)?;
                    let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(mutable)));
                    storage.borrow_mut().initialize(value);
                    self.frame_mut().registers[destination] = Some(Value::from_reference(Rc::new(
                        ReferenceValue::new_storage(storage, mutable),
                    )));
                }
                Instruction::Reborrow {
                    destination,
                    source,
                    mutable,
                } => {
                    let reference = self.take_register(source, instruction.span)?;
                    let Some(reference) = reference.as_reference() else {
                        return Err(BytecodeError::new(
                            "reborrow target is not a reference",
                            instruction.span,
                        ));
                    };
                    let reference = reference
                        .reborrow(mutable)
                        .map_err(|message| BytecodeError::new(message, instruction.span))?;
                    self.frame_mut().registers[destination] =
                        Some(Value::from_reference(Rc::new(reference)));
                }
                Instruction::CreateClosure {
                    destination,
                    function,
                    captures,
                } => {
                    let callee = &self.module.functions[function];
                    let captures = captures
                        .into_iter()
                        .map(|local| self.frame().locals[local].clone())
                        .collect();
                    let type_bindings = self.frame().type_bindings.clone();
                    self.frame_mut().registers[destination] =
                        Some(Value::from_callable(Rc::new(BytecodeFunctionValue {
                            function,
                            name: callee.name.clone(),
                            parameter_count: callee.parameter_count,
                            signature: returns::callable_signature(callee, &[]),
                            captures,
                            bound_arguments: Vec::new(),
                            type_bindings,
                        })));
                }
                Instruction::TakePlace { destination, place } => {
                    let place = self.resolve_place(place, instruction.span)?;
                    let value = self.take_place(&place, instruction.span)?;
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::TakeLocal { destination, local } => {
                    let value = self.frame().locals[local]
                        .borrow_mut()
                        .take()
                        .map_err(|error| access_error(error, instruction.span))?;
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::StoreLocal { local, source } => {
                    let value = self.take_register(source, instruction.span)?;
                    self.frame().locals[local]
                        .borrow_mut()
                        .assign(value)
                        .map_err(|error| assign_error(error, instruction.span))?;
                }
                Instruction::InitLocal {
                    local,
                    source,
                    type_annotation,
                } => {
                    let mut value = self.take_register(source, instruction.span)?;
                    if let Some(expected) = type_annotation {
                        value = self
                            .native_context
                            .storage()
                            .apply_declared(value, &expected)
                            .map_err(|message| BytecodeError::new(message, instruction.span))?;
                    }
                    self.frame().locals[local].borrow_mut().initialize(value);
                }
                Instruction::DropLocal { local } => {
                    self.frame().locals[local].borrow_mut().clear();
                }
                Instruction::BorrowLocal {
                    destination,
                    local,
                    mutable,
                } => {
                    let slot = self.frame().locals[local].clone();
                    {
                        let storage = slot.borrow();
                        storage
                            .read()
                            .map_err(|error| access_error(error, instruction.span))?;
                        if mutable && !storage.is_mutable() {
                            return Err(BytecodeError::new(
                                "cannot mutably borrow immutable local",
                                instruction.span,
                            ));
                        }
                    }
                    self.frame_mut().registers[destination] = Some(Value::from_reference(Rc::new(
                        ReferenceValue::new_storage(slot, mutable),
                    )));
                }
                Instruction::BorrowPlace {
                    destination,
                    place,
                    mutable,
                } => {
                    let place = self.resolve_place(place, instruction.span)?;
                    if mutable && !self.place_path_is_mutable(&place, instruction.span)? {
                        return Err(BytecodeError::new(
                            "cannot mutably borrow through immutable local",
                            instruction.span,
                        ));
                    }
                    let reference = self.place_reference(&place, mutable, instruction.span)?;
                    self.frame_mut().registers[destination] =
                        Some(Value::from_reference(Rc::new(reference)));
                }
                Instruction::Dereference {
                    destination,
                    source,
                } => {
                    let value = self.take_register(source, instruction.span)?;
                    let Some(reference) = value.as_reference() else {
                        return Err(BytecodeError::new(
                            "cannot dereference a non-reference value",
                            instruction.span,
                        ));
                    };
                    self.frame_mut().registers[destination] = Some(
                        reference
                            .read()
                            .map_err(|message| BytecodeError::new(message, instruction.span))?,
                    );
                }
                Instruction::FollowReference {
                    destination,
                    source,
                } => {
                    let value = self.take_register(source, instruction.span)?;
                    let Some(reference) = value.as_reference() else {
                        return Err(BytecodeError::new(
                            "cannot dereference a non-reference value",
                            instruction.span,
                        ));
                    };
                    let nested = reference
                        .projection_next()
                        .map_err(|message| BytecodeError::new(message, instruction.span))?
                        .ok_or_else(|| {
                            BytecodeError::new(
                                "cannot dereference a non-reference value",
                                instruction.span,
                            )
                        })?;
                    self.frame_mut().registers[destination] = Some(Value::from_reference(nested));
                }
                Instruction::StoreDereference { reference, source } => {
                    let reference = self.take_register(reference, instruction.span)?;
                    let value = self.take_register(source, instruction.span)?;
                    let Some(reference) = reference.as_reference() else {
                        return Err(BytecodeError::new(
                            "assignment target is not a reference",
                            instruction.span,
                        ));
                    };
                    reference
                        .write(value)
                        .map_err(|error| assign_error(error, instruction.span))?;
                }
                Instruction::StorePlace { place, source } => {
                    let place = self.resolve_place(place, instruction.span)?;
                    if !self.place_path_is_mutable(&place, instruction.span)? {
                        return Err(BytecodeError::new(
                            "cannot assign through immutable local",
                            instruction.span,
                        ));
                    }
                    let value = self.take_register(source, instruction.span)?;
                    self.store_place(&place, value, instruction.span)?;
                }
                Instruction::IntoIterator {
                    destination,
                    source,
                } => {
                    let source = self.take_register(source, instruction.span)?;
                    let context = &self.native_context;
                    let iterator = match rils_execution::iteration::into_iterator_with_context(
                        source, context,
                    )
                    .map_err(|message| BytecodeError::new(message, instruction.span))?
                    {
                        rils_execution::iteration::IntoIteratorResult::Ready(iterator) => iterator,
                        rils_execution::iteration::IntoIteratorResult::UserDefined(value) => {
                            let methods = self.iterator_methods(&value).ok_or_else(|| {
                                BytecodeError::new(
                                    format!(
                                        "{} does not implement IntoIterator",
                                        value.type_name()
                                    ),
                                    instruction.span,
                                )
                            })?;
                            if let Some(function) = methods.into_iter {
                                self.push_script_call(
                                    function,
                                    vec![value],
                                    ReturnAction::IntoIterator { destination },
                                    instruction.span,
                                )?;
                                continue;
                            }
                            self.script_iterator(value, instruction.span)?
                        }
                    };
                    self.frame_mut().registers[destination] = Some(iterator);
                }
                Instruction::Move {
                    destination,
                    source,
                } => {
                    let value = self.take_register(source, instruction.span)?;
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::Unary {
                    destination,
                    operator,
                    operand,
                } => {
                    let operand = self.take_register(operand, instruction.span)?;
                    self.frame_mut().registers[destination] =
                        Some(self.unary_value(operator, operand, instruction.span)?);
                }
                Instruction::Cast {
                    destination,
                    source,
                    target,
                } => {
                    let source = self.take_register(source, instruction.span)?;
                    self.frame_mut().registers[destination] = Some(
                        crate::numeric::cast_integer(source, target)
                            .map_err(|message| BytecodeError::new(message, instruction.span))?,
                    );
                }
                Instruction::Binary {
                    destination,
                    left,
                    operator,
                    right,
                } => {
                    let left = self.take_register(left, instruction.span)?;
                    let right = self.take_register(right, instruction.span)?;
                    let result = self.binary_value(left, operator, right, instruction.span)?;
                    self.frame_mut().registers[destination] = Some(result);
                }
                Instruction::IntegerBinary {
                    destination,
                    left,
                    operator,
                    right,
                    integer,
                } => {
                    let left = self.take_register(left, instruction.span)?;
                    let right = self.take_register(right, instruction.span)?;
                    self.frame_mut().registers[destination] = Some(
                        crate::numeric::integer_binary_typed(left, integer, operator, right)
                            .map_err(|message| BytecodeError::new(message, instruction.span))?,
                    );
                }
                Instruction::Call {
                    destination,
                    function,
                    arguments,
                } => {
                    self.ensure_call_capacity(instruction.span)?;
                    let arguments = arguments
                        .into_iter()
                        .map(|register| self.take_register(register, instruction.span))
                        .collect::<Result<Vec<_>, _>>()?;
                    let callee = &self.module.functions[function];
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
                        return_action: ReturnAction::Register(destination),
                        return_type,
                        type_bindings,
                    });
                }
                Instruction::CallValue {
                    destination,
                    callee,
                    arguments,
                } => {
                    let callee = self.take_register(callee, instruction.span)?;
                    let Ok(callee) = callee.into_callable::<crate::value::BytecodeFunctionValue>()
                    else {
                        return Err(BytecodeError::new(
                            "value is not a bytecode callable",
                            instruction.span,
                        ));
                    };
                    if arguments.len() != callee.parameter_count {
                        return Err(BytecodeError::new(
                            format!(
                                "function `{}` expects {} arguments, found {}",
                                callee.name,
                                callee.parameter_count,
                                arguments.len()
                            ),
                            instruction.span,
                        ));
                    }
                    self.ensure_call_capacity(instruction.span)?;
                    let mut callee = match Rc::try_unwrap(callee) {
                        Ok(callee) => callee,
                        Err(callee) if callee.bound_arguments.iter().all(Value::is_copy) => {
                            (*callee).clone()
                        }
                        Err(_) => {
                            return Err(BytecodeError::new(
                                "cannot consume a shared method receiver",
                                instruction.span,
                            ));
                        }
                    };
                    let mut call_arguments = std::mem::take(&mut callee.bound_arguments);
                    call_arguments.extend(
                        arguments
                            .into_iter()
                            .map(|register| self.take_register(register, instruction.span))
                            .collect::<Result<Vec<_>, _>>()?,
                    );
                    let function = callee.function;
                    let bytecode_function = &self.module.functions[function];
                    if callee.captures.len() != bytecode_function.capture_count {
                        return Err(BytecodeError::new(
                            "closure environment does not match function layout",
                            instruction.span,
                        ));
                    }
                    if call_arguments.len() != bytecode_function.parameter_count {
                        return Err(BytecodeError::new(
                            "bound function arguments do not match function layout",
                            instruction.span,
                        ));
                    }
                    let mut locals = new_local_storage(bytecode_function);
                    let mut type_bindings = callee.type_bindings.clone();
                    type_bindings.extend(returns::resolve_type_bindings(
                        bytecode_function,
                        call_arguments.iter(),
                    ));
                    let return_type = bytecode_function
                        .return_type
                        .as_ref()
                        .map(|ty| ty.substitute(&type_bindings));
                    for (local, capture) in locals.iter_mut().zip(&callee.captures) {
                        *local = capture.clone();
                    }
                    for (local, argument) in locals
                        .iter()
                        .skip(bytecode_function.capture_count)
                        .zip(call_arguments)
                    {
                        local.borrow_mut().initialize(argument);
                    }
                    self.frames.push(Frame {
                        function,
                        registers: vec![None; bytecode_function.register_count],
                        locals,
                        instruction: 0,
                        return_action: ReturnAction::Register(destination),
                        return_type,
                        type_bindings,
                    });
                }
                Instruction::CallImport {
                    destination,
                    import,
                    arguments,
                } => {
                    let arguments = arguments
                        .into_iter()
                        .map(|register| self.take_register(register, instruction.span))
                        .collect::<Result<Vec<_>, _>>()?;
                    let declaration = &self.module.imports[import];
                    if let Some(parameters) = &declaration.signature.parameters {
                        for (parameter, argument) in parameters.iter().zip(&arguments) {
                            if !parameter.accepts(argument) {
                                return Err(BytecodeError::new(
                                    format!(
                                        "import `{}` argument expects {}, found {}",
                                        declaration.name,
                                        parameter,
                                        argument.type_name()
                                    ),
                                    instruction.span,
                                ));
                            }
                        }
                    }
                    let arguments = rils_execution::native_arguments::prepare(
                        Some(&declaration.signature),
                        &arguments,
                        |value, spec| self.format_value(value, spec, instruction.span),
                    )?;
                    let value = match declaration.name.as_str() {
                        "std::io::print" | "std::io::println" => {
                            if arguments.is_empty() && declaration.name == "std::io::println" {
                                (self.imports[import])(&arguments).map_err(|message| {
                                    BytecodeError::new(message, instruction.span)
                                })?
                            } else {
                                let Some(format) = arguments
                                    .first()
                                    .and_then(|value| value.get_cloned::<String>().ok())
                                else {
                                    return Err(BytecodeError::new(
                                        "output function requires a format string",
                                        instruction.span,
                                    ));
                                };
                                let output = self.format_import_arguments(
                                    &format,
                                    &arguments[1..],
                                    instruction.span,
                                )?;
                                (self.imports[import])(&[
                                    Value::from(rils_execution::value::native_string("{}")),
                                    Value::from(rils_execution::value::native_string(output)),
                                ])
                                .map_err(|message| BytecodeError::new(message, instruction.span))?
                            }
                        }
                        _ => (self.imports[import])(&arguments)
                            .map_err(|message| BytecodeError::new(message, instruction.span))?,
                    };
                    if !declaration.signature.return_type.accepts(&value) {
                        return Err(BytecodeError::new(
                            format!(
                                "import `{}` returned {}, expected {}",
                                declaration.name,
                                value.type_name(),
                                declaration.signature.return_type
                            ),
                            instruction.span,
                        ));
                    }
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::CallNative {
                    destination,
                    import,
                    arguments,
                } => {
                    let arguments = arguments
                        .into_iter()
                        .map(|register| self.take_register(register, instruction.span))
                        .collect::<Result<Vec<_>, _>>()?;
                    let symbol = self.module.native_imports[import].symbol.clone();
                    let value = if crate::runtime_builtins::requires_owned_native_call(&symbol) {
                        let expected = self.module.native_imports[import]
                            .signature
                            .return_type
                            .substitute(&self.frame().type_bindings);
                        self.call_native_owned_symbol(
                            &symbol,
                            arguments,
                            Some(&expected),
                            instruction.span,
                        )?
                    } else {
                        self.call_native_symbol(&symbol, &arguments, instruction.span)?
                    };
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::ConstructRecord {
                    destination,
                    type_id,
                    expected,
                    variant,
                    fields,
                } => {
                    let value = self.construct_record(
                        type_id,
                        &expected,
                        variant,
                        fields,
                        instruction.span,
                    )?;
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::ConstructTupleVariant {
                    destination,
                    type_id,
                    expected,
                    variant,
                    fields,
                } => {
                    let value = self.construct_tuple_variant(
                        type_id,
                        &expected,
                        variant,
                        fields,
                        instruction.span,
                    )?;
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::ConstructUnitVariant {
                    destination,
                    type_id,
                    expected,
                    variant,
                } => {
                    let value = self.construct_unit_variant(
                        type_id,
                        &expected,
                        &variant,
                        instruction.span,
                    )?;
                    self.frame_mut().registers[destination] = Some(value);
                }
                operation @ (Instruction::BuildTuple { .. }
                | Instruction::BuildArray { .. }
                | Instruction::BuildRepeatArray { .. }
                | Instruction::BuildRange { .. }
                | Instruction::BuildOptionNone { .. }
                | Instruction::BuildOptionSome { .. }
                | Instruction::BuildResultOk { .. }
                | Instruction::BuildResultErr { .. }
                | Instruction::ApplyStorage { .. }) => {
                    self.execute_storage(operation, instruction.span)?
                }
                Instruction::TryResult {
                    destination,
                    source,
                } => {
                    let result = self.take_register(source, instruction.span)?;
                    let (structs, enums) = self.type_definitions();
                    let result = crate::value::sum::try_result(result, &structs, &enums)
                        .map_err(|message| BytecodeError::new(message, instruction.span))?;
                    match result {
                        Ok(value) => {
                            self.frame_mut().registers[destination] = Some(value);
                        }
                        Err(error) => {
                            let expected = self.frame().return_type.as_ref().ok_or_else(|| {
                                BytecodeError::new(
                                    "the `?` operator requires a Result return type",
                                    instruction.span,
                                )
                            })?;
                            let error = self
                                .native_context
                                .storage()
                                .propagate_result_error(error, expected)
                                .map_err(|message| BytecodeError::new(message, instruction.span))?;
                            if let Some(value) = self.finish_return(error, instruction.span)? {
                                return Ok(value);
                            }
                        }
                    }
                }
                Instruction::MatchPattern {
                    destination,
                    source,
                    pattern,
                } => {
                    let value = self.take_register(source, instruction.span)?;
                    self.frame_mut().registers[source] = Some(value);
                    let matched = self.frame().registers[source]
                        .as_ref()
                        .is_some_and(|value| pattern_matches(&pattern, value));
                    self.frame_mut().registers[destination] =
                        Some(Value::from(rils_execution::value::native_bool(matched)));
                }
                Instruction::BindPattern { source, pattern } => {
                    let value = self.frame().registers[source]
                        .as_ref()
                        .ok_or_else(|| {
                            BytecodeError::new("match value register is empty", instruction.span)
                        })?
                        .clone();
                    let mut bindings = Vec::new();
                    collect_pattern_bindings(&pattern, &value, &mut bindings)
                        .map_err(|message| BytecodeError::new(message, instruction.span))?;
                    for (local, value) in bindings {
                        self.frame().locals[local].borrow_mut().initialize(value);
                    }
                }
                Instruction::Jump { target } => self.frame_mut().instruction = target,
                Instruction::Branch {
                    condition,
                    then_target,
                    else_target,
                } => {
                    let value = self.frame().registers[condition].as_ref().ok_or_else(|| {
                        BytecodeError::new("branch condition register is empty", instruction.span)
                    })?;
                    self.frame_mut().instruction = if condition_value(value, instruction.span)? {
                        then_target
                    } else {
                        else_target
                    };
                }
                Instruction::IteratorNext {
                    iterator,
                    destination,
                    some_target,
                    none_target,
                } => {
                    let script_iterator = match self.frame().registers[iterator].as_ref() {
                        Some(Value::Native(object)) => {
                            object.with::<BytecodeIteratorValue, _>(Clone::clone).ok()
                        }
                        _ => None,
                    };
                    if let Some(iterator) = script_iterator {
                        let reference = Value::from_reference(Rc::new(
                            ReferenceValue::new_storage(iterator.storage.clone(), true),
                        ));
                        self.push_script_call(
                            iterator.next_function,
                            vec![reference],
                            ReturnAction::IteratorNext {
                                destination,
                                some_target,
                                none_target,
                            },
                            instruction.span,
                        )?;
                        continue;
                    }
                    let item = {
                        let iterator =
                            self.frame_mut().registers[iterator]
                                .as_mut()
                                .ok_or_else(|| {
                                    BytecodeError::new(
                                        "iterator register is empty",
                                        instruction.span,
                                    )
                                })?;
                        rils_execution::iteration::next_builtin(iterator)
                            .ok_or_else(|| {
                                BytecodeError::new(
                                    format!("{} is not an iterator", iterator.type_name()),
                                    instruction.span,
                                )
                            })?
                            .map_err(|message| BytecodeError::new(message, instruction.span))?
                    };
                    if let Some(item) = item {
                        self.frame_mut().registers[destination] = Some(item);
                        self.frame_mut().instruction = some_target;
                    } else {
                        self.frame_mut().instruction = none_target;
                    }
                }
                Instruction::Return { source } => {
                    let value = self.take_register(source, instruction.span)?;
                    if let Some(value) = self.finish_return(value, instruction.span)? {
                        return Ok(value);
                    }
                }
                Instruction::MatchFail => {
                    return Err(BytecodeError::new(
                        "non-exhaustive match reached at runtime",
                        instruction.span,
                    ));
                }
            }
        }
    }

    fn take_register(&mut self, register: usize, span: Span) -> Result<Value, BytecodeError> {
        self.frame_mut().registers[register]
            .take()
            .ok_or_else(|| BytecodeError::new("read from an empty register", span))
    }

    fn take_registers(
        &mut self,
        registers: Vec<usize>,
        span: Span,
    ) -> Result<Vec<Value>, BytecodeError> {
        registers
            .into_iter()
            .map(|register| self.take_register(register, span))
            .collect()
    }

    fn frame(&self) -> &Frame {
        self.frames.last().expect("VM always has an active frame")
    }

    fn frame_mut(&mut self) -> &mut Frame {
        self.frames
            .last_mut()
            .expect("VM always has an active frame")
    }

    fn current_function(&self) -> &BytecodeFunction {
        &self.module.functions[self.frame().function]
    }
}
