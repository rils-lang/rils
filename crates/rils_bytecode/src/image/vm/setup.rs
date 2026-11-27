use super::*;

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

    pub(in crate::image) fn new(
        module: &'a BytecodeModule,
        imports: Vec<host::HostBinding>,
        host_value_formatter: Option<Rc<crate::HostValueFormatter>>,
        mut native_context: crate::runtime_builtins::NativeOwnedContext,
        limits: crate::ExecutionLimits,
    ) -> Result<Self, BytecodeError> {
        register_type_traits(module)?;
        let linked_types = extend_module_types(&mut native_context, module)?;
        validate_copy_types(module, &native_context)?;
        let entry = &module.functions[module.entry];
        Ok(Self {
            module_slots: module.initial_slots(&native_context)?,
            module,
            linked_types,
            imports,
            host_value_formatter,
            native_context: Rc::new(native_context),
            frames: vec![Frame {
                function: module.entry,
                registers: vec![None; entry.register_count],
                locals: new_local_storage(entry),
                instruction: 0,
                return_action: ReturnAction::Complete,
                return_type: None,
                type_bindings: HashMap::new(),
            }],
            steps: 0,
            max_steps: limits.max_steps,
            max_call_depth: limits.max_call_depth,
            record_layouts: RefCell::default(),
            field_lookups: RefCell::default(),
            constructors: HashMap::new(),
            root_is_module_entry: true,
        })
    }

    pub(in crate::image) fn new_call(
        module: &'a BytecodeModule,
        imports: Vec<host::HostBinding>,
        host_value_formatter: Option<Rc<crate::HostValueFormatter>>,
        mut native_context: crate::runtime_builtins::NativeOwnedContext,
        limits: crate::ExecutionLimits,
        function: usize,
        arguments: Vec<Value>,
    ) -> Result<Self, BytecodeError> {
        register_type_traits(module)?;
        let linked_types = extend_module_types(&mut native_context, module)?;
        validate_copy_types(module, &native_context)?;
        let callee = &module.functions[function];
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
        let locals = new_local_storage(callee);
        returns::check_callable_arguments(callee, &arguments, callee.span)?;
        let type_bindings = returns::resolve_type_bindings(callee, arguments.iter());
        let return_type = callee
            .return_type
            .as_ref()
            .map(|ty| ty.substitute(&type_bindings));
        for (local, argument) in locals.iter().zip(arguments) {
            local.borrow_mut().initialize(argument);
        }
        Ok(Self {
            module_slots: module.initial_slots(&native_context)?,
            module,
            linked_types,
            imports,
            host_value_formatter,
            native_context: Rc::new(native_context),
            frames: vec![Frame {
                function,
                registers: vec![None; callee.register_count],
                locals,
                instruction: 0,
                return_action: ReturnAction::Complete,
                return_type,
                type_bindings,
            }],
            steps: 0,
            max_steps: limits.max_steps,
            max_call_depth: limits.max_call_depth,
            record_layouts: RefCell::default(),
            field_lookups: RefCell::default(),
            constructors: HashMap::new(),
            root_is_module_entry: false,
        })
    }
}

fn register_type_traits(module: &BytecodeModule) -> Result<(), BytecodeError> {
    let targets = super::super::copy_targets::targets(module)?;
    for ty in &module.types {
        let (name, policy) = match ty {
            RuntimeType::Struct(definition) => (&definition.name, &definition.copy_policy),
            RuntimeType::Enum(definition) => (&definition.name, &definition.copy_policy),
        };
        let applicable = targets.iter().filter(|target| matches!(target, Type::Named { name: target_name, .. } if target_name == name)).cloned().collect::<HashSet<_>>();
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
