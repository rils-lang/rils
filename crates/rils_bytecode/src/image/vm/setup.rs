use super::*;

impl VmState {
    pub(in crate::image) fn new(
        module_slots: Option<ModuleSlots>,
        limits: crate::ExecutionLimits,
    ) -> Self {
        Self {
            module_slots,
            frames: Vec::new(),
            steps: 0,
            max_steps: limits.max_steps,
            max_call_depth: limits.max_call_depth,
            record_layouts: RefCell::default(),
            field_lookups: RefCell::default(),
            constructors: HashMap::new(),
            root_is_module_entry: false,
        }
    }
}

impl<'a> VirtualMachine<'a> {
    pub(super) fn type_definitions(
        &self,
    ) -> (
        Vec<Rc<rils_execution::value::StructType>>,
        Vec<Rc<rils_execution::value::EnumType>>,
    ) {
        (
            self.native_context.structs.clone(),
            self.native_context.enums.clone(),
        )
    }

    pub(in crate::image) fn from_linked(
        linked: &'a instance::LinkedBytecodeInner,
        state: &'a mut VmState,
    ) -> Self {
        Self {
            module: &linked.module,
            linked_types: linked.linked_types(),
            imports: &linked.imports,
            host_value_formatter: &linked.host_value_formatter,
            native_context: &linked.native_context,
            state,
        }
    }

    pub(in crate::image) fn from_parts(
        module: &'a BytecodeModule,
        linked_types: &'a [RuntimeType],
        imports: &'a [host::HostBinding],
        host_value_formatter: &'a Option<Rc<crate::HostValueFormatter>>,
        native_context: &'a Rc<crate::runtime_builtins::NativeOwnedContext>,
        state: &'a mut VmState,
    ) -> Self {
        Self {
            module,
            linked_types,
            imports,
            host_value_formatter,
            native_context,
            state,
        }
    }

    pub(in crate::image) fn run_entry(&mut self) -> Result<Value, BytecodeError> {
        if !self.module.executable {
            return Err(BytecodeError::new(
                "a library without an execution entry cannot run; select a script or a library with `fn main()`",
                Span::default(),
            ));
        }
        let data_len = self.module.data.len();
        if let Some(slots) = self.state.module_slots.as_mut()
            && slots.len() > data_len
        {
            Rc::make_mut(slots).truncate(data_len);
        }
        let entry_index = self.module.entry;
        let mut entry = Frame::new(
            entry_index,
            &self.module.functions[entry_index],
            Vec::new(),
            &[],
            ReturnAction::Complete,
            HashMap::new(),
        );
        entry.return_type = None;
        self.state.steps = 0;
        self.state.frames.clear();
        self.state.frames.push(entry);
        self.state.root_is_module_entry = true;
        let result = self.execute();
        self.state.frames.clear();
        result
    }

    pub(in crate::image) fn run_function(
        &mut self,
        function: usize,
        arguments: Vec<Value>,
    ) -> Result<Value, BytecodeError> {
        let callee = self.module.functions.get(function).ok_or_else(|| {
            BytecodeError::new("function index is out of bounds", Span::default())
        })?;
        if callee.capture_count != 0 {
            return Err(BytecodeError::new(
                format!("function `{}` requires a closure environment", callee.name),
                callee.span,
            ));
        }
        if arguments.len() != callee.parameter_count {
            return Err(BytecodeError::new(
                format!(
                    "function `{}` expects {} arguments, found {}",
                    callee.name,
                    callee.parameter_count,
                    arguments.len()
                ),
                callee.span,
            ));
        }
        returns::check_callable_arguments(callee, &arguments, callee.span)?;
        let frame = Frame::new(
            function,
            callee,
            arguments,
            &[],
            ReturnAction::Complete,
            HashMap::new(),
        );
        self.state.steps = 0;
        self.state.frames.clear();
        self.state.frames.push(frame);
        self.state.root_is_module_entry = false;
        let result = self.execute();
        self.state.frames.clear();
        result
    }
}

pub(in crate::image) fn prepare_linked_types<'a>(
    module: &'a BytecodeModule,
    host: &BytecodeHost,
) -> Result<
    (
        std::borrow::Cow<'a, [RuntimeType]>,
        crate::runtime_builtins::NativeOwnedContext,
    ),
    BytecodeError,
> {
    register_type_traits(module)?;
    let mut native_context = host.declarations.clone();
    let linked_types = extend_module_types(&mut native_context, module)?;
    validate_copy_types(module, &native_context)?;
    Ok((linked_types, native_context))
}

fn register_type_traits(module: &BytecodeModule) -> Result<(), BytecodeError> {
    let targets = super::super::copy_targets::targets(module)?;
    for ty in &module.types {
        let (name, policy) = match ty {
            RuntimeType::Struct(definition) => (&definition.name, &definition.copy_policy),
            RuntimeType::Enum(definition) => (&definition.name, &definition.copy_policy),
        };
        let applicable = targets
            .iter()
            .filter(
                |target| matches!(target, Type::Named { name: target_name, .. } if target_name == name),
            )
            .cloned()
            .collect::<HashSet<_>>();
        *policy.borrow_mut() = if applicable.iter().any(|ty| !ty.is_concrete_type()) {
            rils_execution::value::copy_policy::CopyPolicy::Nominal
        } else {
            rils_execution::value::copy_policy::CopyPolicy::Instances(applicable)
        };
    }
    for implementation in &module.trait_implementations {
        if !matches!(implementation.trait_name.as_str(), "Eq" | "Hash" | "Copy") {
            continue;
        }
        let target = super::super::copy_targets::target(
            module,
            &implementation.target,
            &implementation.trait_name,
        )?;
        let Type::Named {
            name: target_name,
            arguments,
        } = &target
        else {
            continue;
        };
        for ty in &module.types {
            match ty {
                RuntimeType::Struct(definition) if &definition.name == target_name => {
                    if !arguments.is_empty() && target.is_concrete_type() {
                        definition
                            .trait_instances
                            .borrow_mut()
                            .insert((target.clone(), implementation.trait_name.clone()));
                    } else {
                        definition
                            .implemented_traits
                            .borrow_mut()
                            .insert(implementation.trait_name.clone());
                    }
                }
                RuntimeType::Enum(definition) if &definition.name == target_name => {
                    if !arguments.is_empty() && target.is_concrete_type() {
                        definition
                            .trait_instances
                            .borrow_mut()
                            .insert((target.clone(), implementation.trait_name.clone()));
                    } else {
                        definition
                            .implemented_traits
                            .borrow_mut()
                            .insert(implementation.trait_name.clone());
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn extend_module_types<'a>(
    context: &mut crate::runtime_builtins::NativeOwnedContext,
    module: &'a BytecodeModule,
) -> Result<std::borrow::Cow<'a, [RuntimeType]>, BytecodeError> {
    let mut linked = std::borrow::Cow::Borrowed(module.types.as_slice());
    for (index, definition) in module.types.iter().enumerate() {
        match definition {
            RuntimeType::Struct(definition) => {
                if let Some(existing) = context
                    .structs
                    .iter_mut()
                    .find(|existing| existing.name == definition.name)
                {
                    *existing = definition.clone();
                } else {
                    context.structs.push(definition.clone());
                }
            }
            RuntimeType::Enum(definition) => {
                if let Some(existing) = context
                    .enums
                    .iter_mut()
                    .find(|existing| existing.name == definition.name)
                {
                    *existing = if existing.host_definition.is_some() {
                        let host = Rc::new(
                            rils_execution::value::host_declarations::link_enum_declaration(
                                definition, existing,
                            )
                            .map_err(|message| BytecodeError::new(message, Span::default()))?,
                        );
                        linked.to_mut()[index] = RuntimeType::Enum(host.clone());
                        host
                    } else {
                        definition.clone()
                    };
                } else {
                    context.enums.push(definition.clone());
                }
            }
        }
    }
    Ok(linked)
}

fn validate_copy_types(
    module: &BytecodeModule,
    context: &crate::runtime_builtins::NativeOwnedContext,
) -> Result<(), BytecodeError> {
    for ty in super::super::copy_targets::targets(module)? {
        if !context.type_is_copy(&ty) {
            return Err(BytecodeError::new(
                format!("`{ty}` cannot implement Copy because it contains non-Copy fields"),
                Span::default(),
            ));
        }
    }
    Ok(())
}
