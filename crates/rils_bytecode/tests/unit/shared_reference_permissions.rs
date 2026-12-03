use super::*;

#[test]
fn nested_shared_dereference_reads_without_exposing_mutable_handle() {
    let source = include_str!("../fixtures/native_sum_callbacks/references.rils");
    let module = compile(source).unwrap();
    assert!(module.functions.iter().any(|function| {
        function
            .instructions
            .iter()
            .any(|instruction| match &instruction.instruction {
                Instruction::FollowReference { .. } => true,
                Instruction::TakePlace { place, .. } => place
                    .projections
                    .iter()
                    .any(|step| matches!(step, BytecodeProjection::Deref)),
                _ => false,
            })
    }));
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for candidate in [&module, &loaded] {
        assert_eq!(
            candidate.execute_value().unwrap().get_cloned::<i32>(),
            Ok(42)
        );
    }
}

fn make_outer_borrow_shared(module: &mut BytecodeModule) {
    let outer_borrow = module.functions[module.entry]
        .instructions
        .iter_mut()
        .rev()
        .find_map(|instruction| match &mut instruction.instruction {
            Instruction::BorrowLocal { mutable, .. } if *mutable => Some(mutable),
            _ => None,
        })
        .expect("the outer mutable borrow must be present");
    *outer_borrow = false;
    module
        .verify()
        .expect("the tampered bytecode is well formed");
}

#[test]
fn verified_bytecode_cannot_extract_mutable_references_through_shared_borrows() {
    for source in [
        include_str!("../fixtures/native_records/bytecode_mutable_tuple_extract.rils"),
        include_str!("../fixtures/native_records/bytecode_mutable_reference_extract.rils"),
        include_str!("../fixtures/native_records/one_dereference.rils"),
    ] {
        let mut module = compile(source).expect("the mutable version is legal");
        assert_eq!(module.execute_value().unwrap().get_cloned::<i32>(), Ok(42));

        // Change only the outer borrow. The verifier checks operands, not inferred
        // source types, so the VM must still enforce the reference's permission.
        make_outer_borrow_shared(&mut module);

        let image = module.to_bytes().expect("the module serializes");
        let loaded = BytecodeModule::from_bytes(&image).expect("the module loads");
        for candidate in [&module, &loaded] {
            let error = candidate.execute_value().expect_err(source);
            assert!(
                error.message.contains("cannot extract a mutable reference")
                    || (error.message.contains("mutable") && error.message.contains("shared"))
                    || error.message.contains("immutable"),
                "{source}: {error}"
            );
        }
    }
}

#[test]
fn verified_bytecode_cannot_call_mutable_method_through_shared_borrow() {
    let source = include_str!("../fixtures/native_records/bytecode_mutable_tuple_method.rils");
    let mut module = compile(source).expect("the mutable version is legal");
    assert_eq!(module.execute_value().unwrap().get_cloned::<i32>(), Ok(42));
    make_outer_borrow_shared(&mut module);
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for candidate in [&module, &loaded] {
        let error = candidate.execute_value().expect_err(source);
        assert!(
            error.message.contains("mutable") || error.message.contains("shared"),
            "{source}: {error}"
        );
    }
}

#[test]
fn verified_bytecode_cannot_use_followed_reference_to_gain_mutable_access() {
    let source = include_str!("../fixtures/native_records/bytecode_mutable_reference_extract.rils");
    let mut module = compile(source).unwrap();
    make_outer_borrow_shared(&mut module);
    if let Some(instruction) = module.functions[module.entry]
        .instructions
        .iter_mut()
        .find(|instruction| matches!(instruction.instruction, Instruction::Dereference { .. }))
    {
        let Instruction::Dereference {
            destination,
            source: source_register,
        } = &instruction.instruction
        else {
            unreachable!("the instruction was selected above")
        };
        instruction.instruction = Instruction::FollowReference {
            destination: *destination,
            source: *source_register,
        };
    }
    module.verify().unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for candidate in [&module, &loaded] {
        let error = candidate.execute_value().expect_err(source);
        assert!(
            error.message.contains("mutable")
                || error.message.contains("shared")
                || error.message.contains("immutable"),
            "{error}"
        );
    }
}

#[test]
fn verified_bytecode_rejects_cyclic_reference_projection() {
    let source = include_str!("../fixtures/native_records/bytecode_self_reference.rils");
    let mut module = compile(source).unwrap();
    let function = module
        .functions
        .iter_mut()
        .find(|function| function.name == "run")
        .expect("the fixture defines run");
    let (borrow_position, register, item, span) = function
        .instructions
        .iter()
        .enumerate()
        .find_map(|(position, instruction)| match &instruction.instruction {
            Instruction::BorrowLocal {
                destination,
                local,
                mutable: true,
            } => Some((position, *destination, *local, instruction.span)),
            _ => None,
        })
        .expect("the fixture borrows item");
    let (view_position, view) = function.instructions[borrow_position + 1..]
        .iter()
        .enumerate()
        .find_map(|(position, instruction)| match &instruction.instruction {
            Instruction::InitLocal { local, source, .. } if *source == register => {
                Some((borrow_position + 1 + position, *local))
            }
            _ => None,
        })
        .expect("the fixture stores the reference");
    function.instructions.insert(
        view_position + 1,
        SpannedInstruction {
            instruction: Instruction::TakePlace {
                destination: register,
                place: BytecodePlace {
                    local: view,
                    projections: vec![BytecodeProjection::Field("value".into())],
                },
            },
            span,
        },
    );
    function.instructions.splice(
        borrow_position + 1..borrow_position + 1,
        [
            // Reinitialize the borrowed local with its own reference. The image
            // is structurally valid even though the source language forbids it.
            SpannedInstruction {
                instruction: Instruction::InitLocal {
                    module_slot: None,
                    local: item,
                    source: register,
                },
                span,
            },
            SpannedInstruction {
                instruction: Instruction::TakeLocal {
                    destination: register,
                    local: item,
                },
                span,
            },
        ],
    );
    module.verify().unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for candidate in [&module, &loaded] {
        let error = candidate.execute_value().expect_err(source);
        assert!(
            error.message.contains("cyclic reference projection")
                || error.message.contains("layout type mismatch"),
            "{error}"
        );
    }
}
