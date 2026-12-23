use super::*;

fn encode_place(place: rils_compiler::mir::MirPlace) -> BytecodePlace {
    BytecodePlace {
        local: place.local,
        projections: place
            .projections
            .into_iter()
            .map(|projection| match projection {
                rils_compiler::mir::MirProjection::Field(field) => BytecodeProjection::Field(field),
                rils_compiler::mir::MirProjection::RecordField { type_id, index } => {
                    BytecodeProjection::RecordField { type_id, index }
                }
                rils_compiler::mir::MirProjection::TupleField(index) => {
                    BytecodeProjection::TupleField(index)
                }
                rils_compiler::mir::MirProjection::Index(index) => BytecodeProjection::Index(index),
                rils_compiler::mir::MirProjection::Deref => BytecodeProjection::Deref,
            })
            .collect(),
    }
}

pub(super) fn encode(program: MirProgram) -> Result<BytecodeModule, CompileError> {
    let types: Vec<_> = program.types.into_iter().map(runtime_type).collect();
    let mut imports = Vec::new();
    let mut import_ids = HashMap::new();
    let mut native_imports = Vec::new();
    let mut native_import_ids = Vec::new();
    let mut functions = Vec::with_capacity(program.functions.len());
    for function in program.functions {
        functions.push(encode_function(
            function,
            &types,
            &mut imports,
            &mut import_ids,
            &mut native_imports,
            &mut native_import_ids,
        )?);
    }
    let module = BytecodeModule {
        data: program.data,
        instance_data: None,
        sources: program.sources,
        functions,
        types,
        imports,
        native_imports,
        native_targets: Rc::default(),
        iterators: program
            .iterators
            .into_iter()
            .map(|(name, methods)| {
                (
                    name,
                    BytecodeIteratorMethods {
                        into_iter: methods.into_iter,
                        next: methods.next,
                    },
                )
            })
            .collect(),
        trait_implementations: program
            .trait_implementations
            .into_iter()
            .map(|implementation| BytecodeTraitImplementation {
                target: implementation.target,
                trait_name: implementation.trait_name,
                source: implementation.source,
                methods: implementation.methods,
                generic_methods: implementation.generic_methods,
            })
            .collect(),
        entry: program.entry,
        executable: true,
    };
    module
        .verify_and_link()
        .map_err(|error| CompileError::new(error.message, error.span))
}

fn runtime_type(definition: HirTypeDefinition) -> RuntimeType {
    match definition {
        HirTypeDefinition::Struct {
            name,
            opaque_native,
            generic_parameters,
            fields,
        } => RuntimeType::Struct(Rc::new(StructType {
            opaque_native,
            name,
            generic_parameters,
            fields,
            field_indices: Default::default(),
            methods: RefCell::new(HashMap::new()),
            trait_methods: RefCell::new(HashMap::new()),
            copy_policy: Default::default(),
            trait_instances: Default::default(),
            implemented_traits: RefCell::new(HashSet::new()),
            associated_types: RefCell::new(HashMap::new()),
        })),
        HirTypeDefinition::Enum {
            name,
            generic_parameters,
            variants,
        } => RuntimeType::Enum(Rc::new(EnumType {
            host_definition: None,
            name,
            generic_parameters,
            variants,
            methods: RefCell::new(HashMap::new()),
            trait_methods: RefCell::new(HashMap::new()),
            copy_policy: Default::default(),
            trait_instances: Default::default(),
            implemented_traits: RefCell::new(HashSet::new()),
            associated_types: RefCell::new(HashMap::new()),
        })),
    }
}

fn encode_function(
    program: MirFunction,
    types: &[RuntimeType],
    imports: &mut Vec<BytecodeImport>,
    import_ids: &mut HashMap<String, usize>,
    native_imports: &mut Vec<BytecodeNativeImport>,
    native_import_ids: &mut Vec<(String, FunctionSignature, usize)>,
) -> Result<BytecodeFunction, CompileError> {
    let mut offsets = Vec::with_capacity(program.blocks.len());
    let mut offset = 0;
    for block in &program.blocks {
        offsets.push(offset);
        offset += block.instructions.len() + usize::from(block.terminator.is_some());
    }
    let mut instructions = Vec::with_capacity(offset);
    for block in program.blocks {
        for instruction in block.instructions {
            instructions.push(SpannedInstruction {
                instruction: match instruction.instruction {
                    MirInstruction::LoadConstant {
                        destination,
                        constant,
                    } => Instruction::LoadConstant {
                        destination,
                        constant,
                    },
                    MirInstruction::LoadFunction {
                        destination,
                        function,
                    } => Instruction::LoadFunction {
                        destination,
                        function,
                    },
                    MirInstruction::BindMethod {
                        destination,
                        function,
                        receiver,
                    } => Instruction::BindMethod {
                        destination,
                        function,
                        receiver,
                    },
                    MirInstruction::BorrowTemporary {
                        destination,
                        source,
                        mutable,
                    } => Instruction::BorrowTemporary {
                        destination,
                        source,
                        mutable,
                    },
                    MirInstruction::Reborrow {
                        destination,
                        source,
                        mutable,
                    } => Instruction::Reborrow {
                        destination,
                        source,
                        mutable,
                    },
                    MirInstruction::CoerceStr {
                        destination,
                        source,
                    } => Instruction::CoerceStr {
                        destination,
                        source,
                    },
                    MirInstruction::CoerceSlice {
                        destination,
                        source,
                        mutable,
                    } => Instruction::CoerceSlice {
                        destination,
                        source,
                        mutable,
                    },
                    MirInstruction::CreateClosure {
                        destination,
                        function,
                        captures,
                    } => Instruction::CreateClosure {
                        destination,
                        function,
                        captures,
                    },
                    MirInstruction::TakeLocal { destination, local } => {
                        Instruction::TakeLocal { destination, local }
                    }
                    MirInstruction::TakePlace { destination, place } => Instruction::TakePlace {
                        destination,
                        place: encode_place(place),
                    },
                    MirInstruction::StoreLocal { local, source } => {
                        Instruction::StoreLocal { local, source }
                    }
                    MirInstruction::BindModuleLocal { local, slot } => {
                        Instruction::BindModuleLocal { local, slot }
                    }
                    MirInstruction::InitLocal {
                        module_slot,
                        local,
                        source,
                    } => Instruction::InitLocal {
                        module_slot,
                        local,
                        source,
                    },
                    MirInstruction::DropLocal { local } => Instruction::DropLocal { local },
                    MirInstruction::DropRegister { register } => {
                        Instruction::DropRegister { register }
                    }
                    MirInstruction::BorrowLocal {
                        destination,
                        local,
                        mutable,
                    } => Instruction::BorrowLocal {
                        destination,
                        local,
                        mutable,
                    },
                    MirInstruction::BorrowPlace {
                        destination,
                        place,
                        mutable,
                    } => Instruction::BorrowPlace {
                        destination,
                        place: encode_place(place),
                        mutable,
                    },
                    MirInstruction::Dereference {
                        destination,
                        source,
                    } => Instruction::Dereference {
                        destination,
                        source,
                    },
                    MirInstruction::FollowReference {
                        destination,
                        source,
                    } => Instruction::FollowReference {
                        destination,
                        source,
                    },
                    MirInstruction::StoreDereference { reference, source } => {
                        Instruction::StoreDereference { reference, source }
                    }
                    MirInstruction::StorePlace { place, source } => Instruction::StorePlace {
                        place: encode_place(place),
                        source,
                    },
                    MirInstruction::IntoIterator {
                        destination,
                        source,
                    } => Instruction::IntoIterator {
                        destination,
                        source,
                    },
                    MirInstruction::Unary {
                        destination,
                        operator,
                        operand,
                    } => Instruction::Unary {
                        destination,
                        operator,
                        operand,
                    },
                    MirInstruction::NumericUnary {
                        destination,
                        operator,
                        operand,
                        kind,
                    } => Instruction::NumericUnary {
                        destination,
                        operator,
                        operand,
                        kind,
                    },
                    MirInstruction::Cast {
                        destination,
                        source,
                        from,
                        target,
                    } => Instruction::Cast {
                        destination,
                        source,
                        from,
                        target,
                    },
                    MirInstruction::Binary {
                        destination,
                        left,
                        operator,
                        right,
                    } => Instruction::Binary {
                        destination,
                        left,
                        operator,
                        right,
                    },
                    MirInstruction::IntegerBinary {
                        destination,
                        left,
                        operator,
                        right,
                        integer,
                    } => Instruction::IntegerBinary {
                        destination,
                        left,
                        operator,
                        right,
                        integer,
                    },
                    MirInstruction::FloatBinary {
                        destination,
                        left,
                        operator,
                        right,
                        float,
                    } => Instruction::FloatBinary {
                        destination,
                        left,
                        operator,
                        right,
                        float,
                    },
                    MirInstruction::Call {
                        destination,
                        function,
                        arguments,
                    } => Instruction::Call {
                        destination,
                        function,
                        arguments,
                    },
                    MirInstruction::CallValue {
                        destination,
                        callee,
                        arguments,
                    } => Instruction::CallValue {
                        destination,
                        callee,
                        arguments,
                    },
                    MirInstruction::CallImport {
                        destination,
                        name,
                        signature,
                        capability,
                        arguments,
                    } => {
                        let import_key = format!("{name}\0{signature:?}");
                        let import = if let Some(import) = import_ids.get(&import_key).copied() {
                            let existing = &imports[import];
                            if existing.signature != signature || existing.capability != capability
                            {
                                return Err(CompileError::unsupported(
                                    format!("inconsistent import declaration for `{name}`"),
                                    instruction.span,
                                ));
                            }
                            import
                        } else {
                            let import = imports.len();
                            imports.push(BytecodeImport {
                                name: name.clone(),
                                signature,
                                abi_version: BYTECODE_HOST_ABI_VERSION,
                                capability,
                            });
                            import_ids.insert(import_key, import);
                            import
                        };
                        Instruction::CallImport {
                            destination,
                            import,
                            arguments,
                        }
                    }
                    MirInstruction::CallNative {
                        destination,
                        symbol,
                        parameter_types,
                        return_type,
                        arguments,
                    } => {
                        let signature = FunctionSignature::fixed(parameter_types, return_type);
                        let import = if let Some((_, _, index)) = native_import_ids
                            .iter()
                            .find(|(known, known_sig, _)| {
                                known == &symbol && known_sig == &signature
                            }) {
                            *index
                        } else {
                            let exists = rils_builtins::native_member(&symbol)
                                .and_then(
                                    rils_frontend::standard_library::erased_builtin_member_signature,
                                )
                                .or_else(|| {
                                    rils_frontend::standard_library::erased_intrinsic_symbol_signature(
                                        &symbol,
                                    )
                                })
                                .or_else(|| {
                                    rils_builtins::native_function(&symbol).and_then(|function| {
                                        rils_frontend::standard_library::erased_standard_function_signature(
                                            function.path,
                                        )
                                    })
                                })
                                .is_some();
                            if !exists {
                                return Err(CompileError::unsupported(
                                    format!(
                                        "native symbol `{symbol}` is unavailable or has no signature"
                                    ),
                                    instruction.span,
                                ));
                            }
                            let index = native_imports.len();
                            native_imports.push(BytecodeNativeImport {
                                symbol: symbol.clone(),
                                signature: signature.clone(),
                            });
                            native_import_ids.push((symbol, signature, index));
                            index
                        };
                        Instruction::CallNative {
                            destination,
                            import,
                            arguments,
                        }
                    }
                    MirInstruction::ConstructRecord {
                        destination,
                        type_id,
                        expected,
                        variant,
                        fields,
                    } => super::construction::encode(
                        types,
                        destination,
                        type_id,
                        expected,
                        variant.as_deref(),
                        super::construction::Fields::Named(fields),
                        instruction.span,
                    )?,
                    MirInstruction::ConstructTupleVariant {
                        destination,
                        type_id,
                        expected,
                        variant,
                        fields,
                    } => super::construction::encode(
                        types,
                        destination,
                        type_id,
                        expected,
                        Some(&variant),
                        super::construction::Fields::Tuple(fields),
                        instruction.span,
                    )?,
                    MirInstruction::ConstructUnitVariant {
                        destination,
                        type_id,
                        expected,
                        variant,
                    } => super::construction::encode(
                        types,
                        destination,
                        type_id,
                        expected,
                        Some(&variant),
                        super::construction::Fields::Unit,
                        instruction.span,
                    )?,
                    MirInstruction::BuildTuple {
                        expected,
                        destination,
                        elements,
                    } => Instruction::BuildTuple {
                        expected,
                        destination,
                        elements,
                    },
                    MirInstruction::BuildArray {
                        expected,
                        destination,
                        elements,
                    } => Instruction::BuildArray {
                        expected,
                        destination,
                        elements,
                    },
                    MirInstruction::BuildRepeatArray {
                        expected,
                        destination,
                        value,
                        count,
                    } => Instruction::BuildRepeatArray {
                        expected,
                        destination,
                        value,
                        count,
                    },
                    MirInstruction::BuildRange {
                        destination,
                        start,
                        end,
                    } => Instruction::BuildRange {
                        destination,
                        start,
                        end,
                    },
                    MirInstruction::BuildOptionNone {
                        destination,
                        item_type,
                    } => Instruction::BuildOptionNone {
                        destination,
                        item_type,
                    },
                    MirInstruction::BuildOptionSome {
                        destination,
                        source,
                        item_type,
                    } => Instruction::BuildOptionSome {
                        destination,
                        source,
                        item_type,
                    },
                    MirInstruction::BuildResultOk {
                        destination,
                        source,
                        result_type,
                    } => Instruction::BuildResultOk {
                        destination,
                        source,
                        result_type,
                    },
                    MirInstruction::BuildResultErr {
                        destination,
                        source,
                        result_type,
                    } => Instruction::BuildResultErr {
                        destination,
                        source,
                        result_type,
                    },
                    MirInstruction::TryResult {
                        destination,
                        source,
                    } => Instruction::TryResult {
                        destination,
                        source,
                    },
                    MirInstruction::ReadTag {
                        destination,
                        source,
                        type_id,
                    } => Instruction::ReadTag {
                        destination,
                        source,
                        type_id,
                    },
                    MirInstruction::ProjectField {
                        destination,
                        source,
                        type_id,
                        variant,
                        field,
                        access,
                    } => Instruction::ProjectField {
                        destination,
                        source,
                        type_id,
                        variant,
                        field,
                        access,
                    },
                    MirInstruction::ProjectElement {
                        destination,
                        source,
                        index,
                        access,
                    } => Instruction::ProjectElement {
                        destination,
                        source,
                        index,
                        access,
                    },
                },
                span: instruction.span,
            });
        }
        let Some(terminator) = block.terminator else {
            continue;
        };
        instructions.push(SpannedInstruction {
            instruction: match terminator.terminator {
                MirTerminator::Goto(block) => Instruction::Jump {
                    target: offsets[block],
                },
                MirTerminator::Branch {
                    condition,
                    then_block,
                    else_block,
                } => Instruction::Branch {
                    condition,
                    then_target: offsets[then_block],
                    else_target: offsets[else_block],
                },
                MirTerminator::SwitchTag {
                    tag,
                    targets,
                    default,
                } => Instruction::SwitchTag {
                    tag,
                    targets: targets
                        .into_iter()
                        .map(|(value, block)| (value, offsets[block]))
                        .collect(),
                    default: offsets[default],
                },
                MirTerminator::IteratorNext {
                    iterator,
                    destination,
                    some_block,
                    none_block,
                } => Instruction::IteratorNext {
                    iterator,
                    destination,
                    some_target: offsets[some_block],
                    none_target: offsets[none_block],
                },
                MirTerminator::Return(source) => Instruction::Return { source },
                MirTerminator::MatchFail => Instruction::MatchFail,
            },
            span: terminator.span,
        });
    }
    let constants = program
        .constants
        .into_iter()
        .map(|constant| match constant {
            HirLiteral::Unit => Constant::Unit,
            HirLiteral::Bool(value) => Constant::Bool(value),
            HirLiteral::I8(value) => Constant::I8(value),
            HirLiteral::I16(value) => Constant::I16(value),
            HirLiteral::I32(value) => Constant::I32(value),
            HirLiteral::I64(value) => Constant::I64(value),
            HirLiteral::I128(value) => Constant::I128(value),
            HirLiteral::Isize(value) => Constant::Isize(value),
            HirLiteral::U8(value) => Constant::U8(value),
            HirLiteral::U16(value) => Constant::U16(value),
            HirLiteral::U32(value) => Constant::U32(value),
            HirLiteral::U64(value) => Constant::U64(value),
            HirLiteral::U128(value) => Constant::U128(value),
            HirLiteral::Usize(value) => Constant::Usize(value),
            HirLiteral::F32(value) => Constant::F32(value),
            HirLiteral::F64(value) => Constant::F64(value),
            HirLiteral::Char(value) => Constant::Char(value),
            HirLiteral::String(value) => Constant::String(value),
        })
        .collect();
    Ok(BytecodeFunction {
        capability: program.capability,
        parameter_capabilities: program.parameter_capabilities,
        name: program.name,
        exported: program.exported,
        constants,
        instructions,
        register_count: program.register_count,
        register_types: program.register_types,
        local_count: program.local_count,
        local_mutability: program.local_mutability,
        local_types: program.local_types,
        parameter_count: program.parameter_count,
        parameter_types: program.parameter_types,
        return_type: program.return_type,
        capture_count: program.capture_count,
        captured_locals: program.captured_locals,
        span: program.span,
    })
}
