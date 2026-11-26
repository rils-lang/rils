use super::*;

#[test]
fn result_constructors_validate_complete_types_and_registers_before_execution() {
    for (success, source) in [
        (
            true,
            include_str!("../../../tests/fixtures/native_result_constructors/ok.rils"),
        ),
        (
            false,
            include_str!("../../../tests/fixtures/native_result_constructors/err.rils"),
        ),
    ] {
        let module = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for case in 0..7 {
            let mut invalid = loaded.clone();
            let instruction = invalid
                .functions
                .iter_mut()
                .flat_map(|function| &mut function.instructions)
                .find(|instruction| {
                    matches!(
                        (&instruction.instruction, success),
                        (Instruction::BuildResultOk { .. }, true)
                            | (Instruction::BuildResultErr { .. }, false)
                    )
                })
                .unwrap();
            let (destination, source, result_type) = match &mut instruction.instruction {
                Instruction::BuildResultOk {
                    destination,
                    source,
                    result_type,
                }
                | Instruction::BuildResultErr {
                    destination,
                    source,
                    result_type,
                } => (destination, source, result_type),
                _ => unreachable!(),
            };
            match case {
                0 => *result_type = Type::Unknown,
                1 => *result_type = Type::Option(Box::new(Type::I32)),
                2 => *result_type = Type::Result(Box::new(Type::Unknown), Box::new(Type::String)),
                3 => *result_type = Type::Result(Box::new(Type::I32), Box::new(Type::Unknown)),
                4 => {
                    *result_type = Type::Result(
                        Box::new(Type::I32),
                        Box::new(Type::Tuple(vec![Type::Unknown])),
                    )
                }
                5 => *destination = usize::MAX,
                _ => *source = usize::MAX,
            }
            assert!(invalid.verify().is_err(), "Ok={success}, case={case}");
            assert!(invalid.to_bytes().is_err(), "Ok={success}, case={case}");
            assert!(
                invalid.execute_value().is_err(),
                "Ok={success}, case={case}"
            );
        }
        let mut missing_layout = loaded;
        for instruction in missing_layout
            .functions
            .iter_mut()
            .flat_map(|function| &mut function.instructions)
        {
            if let Instruction::BuildResultOk { result_type, .. }
            | Instruction::BuildResultErr { result_type, .. } = &mut instruction.instruction
            {
                // The inactive branch must also have an available layout.
                *result_type = if success {
                    Type::Result(
                        Box::new(Type::named("Item")),
                        Box::new(Type::named("Unregistered")),
                    )
                } else {
                    Type::Result(
                        Box::new(Type::named("Unregistered")),
                        Box::new(Type::named("Failure")),
                    )
                };
            }
        }
        missing_layout.verify().unwrap();
        let error = missing_layout.execute_value().unwrap_err();
        assert!(error.message.contains("Unregistered"), "{error}");
    }
}

#[test]
fn option_constructors_reject_missing_layouts_and_nested_inference_types() {
    for (present, source) in [
        (
            false,
            include_str!("../../../tests/fixtures/native_option_constructors/none.rils"),
        ),
        (
            true,
            include_str!("../../../tests/fixtures/native_option_constructors/owned.rils"),
        ),
    ] {
        let module = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for case in 0..6 {
            let mut invalid = loaded.clone();
            let instruction = invalid
                .functions
                .iter_mut()
                .flat_map(|function| &mut function.instructions)
                .find(|instruction| {
                    matches!(
                        (&instruction.instruction, present),
                        (Instruction::BuildOptionNone { .. }, false)
                            | (Instruction::BuildOptionSome { .. }, true)
                    )
                })
                .unwrap();
            let (destination, item_type) = match &mut instruction.instruction {
                Instruction::BuildOptionNone {
                    destination,
                    item_type,
                } => (destination, item_type),
                Instruction::BuildOptionSome {
                    destination,
                    source,
                    item_type,
                } => {
                    if case == 5 {
                        *source = usize::MAX;
                    }
                    (destination, item_type)
                }
                _ => unreachable!(),
            };
            match case {
                0 => *item_type = Type::Unknown,
                1 => *item_type = Type::Option(Box::new(Type::Unknown)),
                2 => *item_type = Type::Result(Box::new(Type::I32), Box::new(Type::Unknown)),
                3 => *item_type = Type::Tuple(vec![Type::I32, Type::Unknown]),
                _ if case != 5 || !present => *destination = usize::MAX,
                _ => {}
            }
            assert!(invalid.verify().is_err(), "Some={present}, case={case}");
            assert!(invalid.to_bytes().is_err(), "Some={present}, case={case}");
            assert!(
                invalid.execute_value().is_err(),
                "Some={present}, case={case}"
            );
        }
        let mut missing_layout = loaded;
        let instruction = missing_layout
            .functions
            .iter_mut()
            .flat_map(|function| &mut function.instructions)
            .find(|instruction| {
                matches!(
                    (&instruction.instruction, present),
                    (Instruction::BuildOptionNone { .. }, false)
                        | (Instruction::BuildOptionSome { .. }, true)
                )
            })
            .unwrap();
        match &mut instruction.instruction {
            Instruction::BuildOptionNone { item_type, .. }
            | Instruction::BuildOptionSome { item_type, .. } => {
                *item_type = Type::named("Unregistered")
            }
            _ => unreachable!(),
        }
        missing_layout.verify().unwrap();
        let error = missing_layout.execute_value().unwrap_err();
        assert!(error.message.contains("Unregistered"), "{error}");
    }
}

#[test]
fn verifier_rejects_invalid_constructor_types_fields_and_variants() {
    let source = include_str!("../../../tests/fixtures/native_records/verifier.rils");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded.execute_value().unwrap().get_cloned::<i32>().ok(),
        Some(42)
    );
    for case in 0..10 {
        let mut invalid = loaded.clone();
        let instruction = invalid
            .functions
            .iter_mut()
            .flat_map(|f| &mut f.instructions)
            .find_map(|op| match &mut op.instruction {
                Instruction::Construct {
                    type_id,
                    arguments,
                    variant,
                    fields,
                    destination,
                } if variant.is_some() == (case >= 6) => {
                    Some((type_id, arguments, variant, fields, destination))
                }
                _ => None,
            })
            .unwrap();
        let (owner, args, variant, fields, destination) = instruction;
        match case {
            0 => *owner = usize::MAX,
            1 => args.clear(),
            2 => args[0] = Type::Option(Box::new(Type::Unknown)),
            3 => fields.clear(),
            4 => fields.push(fields[0]),
            5 => fields[0] = usize::MAX,
            6 => *variant = Some(usize::MAX),
            7 => *variant = None,
            8 => *destination = usize::MAX,
            _ => args.push(Type::I32),
        }
        assert!(
            invalid.verify().unwrap_err().message.contains("construct"),
            "case {case}"
        );
        assert!(invalid.to_bytes().is_err(), "case {case}");
        assert!(invalid.execute_value().is_err(), "case {case}");
    }
}
