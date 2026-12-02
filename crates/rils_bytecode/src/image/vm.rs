use super::*;

mod calls;
pub(super) mod frame;
mod match_ops;
mod ordering;
mod places;
mod records;
mod returns;
pub(super) mod setup;
mod storage;
mod unary;

pub(super) struct Frame {
    function: usize,
    scalar_slots: Option<Box<[u8]>>,
    registers: frame::Bank<Option<Value>>,
    locals: frame::Bank<StorageRef>,
    instruction: usize,
    return_action: ReturnAction,
    coerce_return: bool,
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

pub(in crate::image) struct VmState {
    pub(super) module_slots: Option<ModuleSlots>,
    pub(super) frames: Vec<Frame>,
    pub(super) steps: usize,
    pub(super) max_steps: usize,
    pub(super) max_call_depth: usize,
    pub(super) field_lookups: RefCell<HashMap<(usize, usize, usize), rils_value::FieldLookup>>,
    pub(super) record_layouts: RefCell<HashMap<usize, rils_value::LayoutBindings<bool>>>,
    pub(super) constructors: HashMap<
        (usize, Vec<Type>, Option<usize>),
        rils_execution::value::storage::BoundConstructor,
    >,
    pub(super) root_is_module_entry: bool,
}

pub(super) struct VirtualMachine<'a> {
    pub(super) module: &'a BytecodeModule,
    pub(super) linked_types: &'a [RuntimeType],
    pub(super) imports: &'a [host::HostBinding],
    pub(super) host_value_formatter: &'a Option<Rc<crate::HostValueFormatter>>,
    pub(super) native_context: &'a Rc<crate::runtime_builtins::NativeOwnedContext>,
    pub(super) state: &'a mut VmState,
}

impl VirtualMachine<'_> {
    pub(super) fn execute(&mut self) -> Result<Value, BytecodeError> {
        let module = self.module;
        loop {
            let frame = self
                .state
                .frames
                .last_mut()
                .expect("VM always has an active frame");
            let function = &module.functions[frame.function];
            if let Some(slots) = frame.scalar_slots.as_mut() {
                let plan = function
                    .scalar_plan
                    .as_ref()
                    .expect("scalar frame has a verified plan");
                if let Some((value, span)) = plan.execute(
                    function,
                    slots,
                    &mut frame.registers,
                    &mut frame.instruction,
                    &mut self.state.steps,
                    self.state.max_steps,
                )? {
                    if let Some(value) = self.finish_return(value, span)? {
                        return Ok(value);
                    }
                    continue;
                }
            }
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
            if frame.scalar_slots.is_none() {
                charge_step(&mut self.state.steps, self.state.max_steps, || {
                    instruction.span
                })?;
            }
            frame.instruction += 1;
            match instruction.instruction {
                Instruction::LoadConstant {
                    destination,
                    constant,
                } => {
                    let value = function.constants[constant].value();
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::LoadFunction {
                    destination,
                    function,
                } => {
                    let callee = &module.functions[function];
                    self.frame_mut().registers[destination] =
                        Some(Value::from_callable(Rc::new(BytecodeFunctionValue {
                            capability: callee.capability,
                            invocation: Default::default(),
                            function,
                            name: callee.name.clone(),
                            parameter_count: callee.parameter_count,
                            signature: returns::callable_signature(callee, 0),
                            captures: Vec::new(),
                            bound_arguments: Vec::new(),
                        })));
                }
                Instruction::BindMethod {
                    destination,
                    function,
                    receiver,
                } => {
                    let receiver = self.take_register(receiver, instruction.span)?;
                    let callee = &module.functions[function];
                    self.frame_mut().registers[destination] =
                        Some(Value::from_callable(Rc::new(BytecodeFunctionValue {
                            capability: callee.capability,
                            invocation: Default::default(),
                            function,
                            name: callee.name.clone(),
                            parameter_count: callee.parameter_count - 1,
                            signature: returns::callable_signature(callee, 1),
                            captures: Vec::new(),
                            bound_arguments: vec![receiver],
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
                    ref captures,
                } => {
                    let callee = &module.functions[function];
                    let captures = captures
                        .iter()
                        .map(|&local| self.frame().locals[local].clone())
                        .collect();
                    self.frame_mut().registers[destination] =
                        Some(Value::from_callable(Rc::new(BytecodeFunctionValue {
                            capability: callee.capability,
                            invocation: Default::default(),
                            function,
                            name: callee.name.clone(),
                            parameter_count: callee.parameter_count,
                            signature: returns::callable_signature(callee, 0),
                            captures,
                            bound_arguments: Vec::new(),
                        })));
                }
                Instruction::TakePlace {
                    destination,
                    ref place,
                } => {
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
                    let mut value = self.take_register(source, instruction.span)?;
                    let expected = &self.current_function().local_types[local];
                    if matches!(expected, Type::Option(_) | Type::Result(_, _)) {
                        value = self
                            .native_context
                            .storage()
                            .apply_declared(value, expected)
                            .map_err(|message| BytecodeError::new(message, instruction.span))?;
                    }
                    self.frame().locals[local]
                        .borrow_mut()
                        .assign(value)
                        .map_err(|error| assign_error(error, instruction.span))?;
                }
                Instruction::DropLocal { local } => {
                    self.frame().locals[local].borrow_mut().clear();
                }
                Instruction::DropRegister { register } => {
                    self.frame_mut().registers[register] = None;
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
                    ref place,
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
                Instruction::StorePlace { ref place, source } => {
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
                    let context = self.native_context;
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
                            return Err(BytecodeError::new(
                                format!("{} has no IntoIterator method", value.type_name()),
                                instruction.span,
                            ));
                        }
                    };
                    self.frame_mut().registers[destination] = Some(iterator);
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
                Instruction::NumericUnary {
                    destination,
                    operator,
                    operand,
                    kind,
                } => {
                    let operand = self.take_register(operand, instruction.span)?;
                    self.frame_mut().registers[destination] = Some(self.numeric_unary_value(
                        operator,
                        operand,
                        kind,
                        instruction.span,
                    )?);
                }
                Instruction::Cast {
                    destination,
                    source,
                    from: _,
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
                Instruction::FloatBinary {
                    destination,
                    left,
                    operator,
                    right,
                    float,
                } => {
                    let left = self.take_register(left, instruction.span)?;
                    let right = self.take_register(right, instruction.span)?;
                    self.frame_mut().registers[destination] = Some(
                        crate::numeric::float_binary_typed(left, float, operator, right)
                            .map_err(|message| BytecodeError::new(message, instruction.span))?,
                    );
                }
                Instruction::Call {
                    destination,
                    function,
                    ref arguments,
                } => {
                    self.ensure_call_capacity(instruction.span)?;
                    let arguments = self.take_registers(arguments, instruction.span)?;
                    let callee = &module.functions[function];
                    returns::check_callable_arguments(callee, &arguments, instruction.span)?;
                    self.state.frames.push(Frame::new(
                        function,
                        callee,
                        arguments,
                        &[],
                        ReturnAction::Register(destination),
                    ));
                }
                Instruction::CallValue {
                    destination,
                    callee,
                    ref arguments,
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
                    let capability = crate::value::callable::CallTarget::capability(&callee);
                    let mut call_arguments = std::mem::take(&mut callee.bound_arguments);
                    call_arguments.extend(self.take_registers(arguments, instruction.span)?);
                    let function = callee.function;
                    let bytecode_function = &module.functions[function];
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
                    returns::check_callable_arguments(
                        bytecode_function,
                        &call_arguments,
                        instruction.span,
                    )?;
                    callee
                        .invocation
                        .begin(capability)
                        .map_err(|message| BytecodeError::new(message, instruction.span))?;
                    self.state.frames.push(Frame::new(
                        function,
                        bytecode_function,
                        call_arguments,
                        &callee.captures,
                        ReturnAction::Register(destination),
                    ));
                }
                Instruction::CallImport {
                    destination,
                    import,
                    ref arguments,
                } => {
                    let arguments = self.take_registers(arguments, instruction.span)?;
                    let declaration = &module.imports[import];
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
                        arguments,
                        |value, spec| self.format_value(value, spec, instruction.span),
                    )?;
                    let value = self.invoke_import(import, arguments, instruction.span)?;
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
                    ref arguments,
                } => {
                    let arguments = self.take_registers(arguments, instruction.span)?;
                    let target = &module.native_targets[import];
                    let expected = target
                        .needs_result_type()
                        .then_some(&module.native_imports[import].signature.return_type);
                    let value =
                        self.invoke_native(target, arguments, expected, instruction.span)?;
                    self.frame_mut().registers[destination] = Some(value);
                }
                Instruction::Construct {
                    destination,
                    type_id,
                    ref arguments,
                    variant,
                    ref fields,
                } => {
                    let value =
                        self.construct(type_id, arguments, variant, fields, instruction.span)?;
                    self.frame_mut().registers[destination] = Some(value);
                }
                ref operation @ (Instruction::BuildTuple { .. }
                | Instruction::BuildArray { .. }
                | Instruction::BuildRepeatArray { .. }
                | Instruction::BuildRange { .. }
                | Instruction::BuildOptionNone { .. }
                | Instruction::BuildOptionSome { .. }
                | Instruction::BuildResultOk { .. }
                | Instruction::BuildResultErr { .. }
                | Instruction::BindModuleLocal { .. }
                | Instruction::InitLocal { .. }) => {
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
                            let expected = &self.current_function().return_type;
                            if !matches!(expected, Type::Result(_, _)) {
                                return Err(BytecodeError::new(
                                    "the `?` operator requires a Result return type",
                                    instruction.span,
                                ));
                            }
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
                Instruction::ReadTag {
                    destination,
                    source,
                    type_id,
                } => {
                    let tag = self.read_tag(source, type_id, instruction.span)?;
                    self.frame_mut().registers[destination] =
                        Some(Value::from(crate::numeric::native_u32(tag)));
                }
                Instruction::ProjectField {
                    destination,
                    source,
                    type_id,
                    variant,
                    field,
                    access,
                } => {
                    let value = self.project_field(
                        source,
                        type_id,
                        variant,
                        field,
                        access,
                        instruction.span,
                    )?;
                    self.frame_mut().registers[destination] = Some(value);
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
                Instruction::SwitchTag {
                    tag,
                    ref targets,
                    default,
                } => {
                    let value = self.take_register(tag, instruction.span)?;
                    let Some(discriminant) = crate::numeric::u32_payload(&value) else {
                        return Err(BytecodeError::new(
                            "switch tag register must contain u32",
                            instruction.span,
                        ));
                    };
                    let next = targets
                        .iter()
                        .find_map(|&(case, target)| (case == discriminant).then_some(target))
                        .unwrap_or(default);
                    self.frame_mut().instruction = next;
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
        registers: &[usize],
        span: Span,
    ) -> Result<Vec<Value>, BytecodeError> {
        registers
            .iter()
            .map(|&register| self.take_register(register, span))
            .collect()
    }

    fn frame(&self) -> &Frame {
        self.state
            .frames
            .last()
            .expect("VM always has an active frame")
    }

    fn frame_mut(&mut self) -> &mut Frame {
        self.state
            .frames
            .last_mut()
            .expect("VM always has an active frame")
    }

    fn current_function(&self) -> &BytecodeFunction {
        &self.module.functions[self.frame().function]
    }
}

#[inline]
pub(super) fn charge_step(
    steps: &mut usize,
    limit: usize,
    span: impl FnOnce() -> Span,
) -> Result<(), BytecodeError> {
    if *steps >= limit {
        *steps = steps.saturating_add(1);
        return Err(step_limit_error(limit, span()));
    }
    *steps += 1;
    Ok(())
}

pub(super) fn step_limit_error(limit: usize, span: Span) -> BytecodeError {
    BytecodeError::new(format!("execution exceeded the {limit} step limit"), span)
}
