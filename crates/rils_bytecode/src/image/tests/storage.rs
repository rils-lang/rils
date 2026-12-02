use super::*;

#[test]
fn storage_operands_round_trip_and_reject_invalid_registers_and_types() {
    let source = include_str!("../../../tests/fixtures/storage/expression.rils");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(
        module.execute_value().unwrap().to_string(),
        loaded.execute_value().unwrap().to_string()
    );
    let register_count = loaded.functions[loaded.entry].register_count;
    for case in 0..3 {
        let mut invalid = loaded.clone();
        match case {
            0 => {
                let dest = invalid.functions[invalid.entry]
                    .instructions
                    .iter_mut()
                    .find_map(|op| match &mut op.instruction {
                        Instruction::BuildOptionSome { destination, .. } => Some(destination),
                        _ => None,
                    })
                    .expect("entry builds Option::Some");
                *dest = register_count;
            }
            1 => {
                let src = invalid.functions[invalid.entry]
                    .instructions
                    .iter_mut()
                    .find_map(|op| match &mut op.instruction {
                        Instruction::BuildOptionSome { source, .. } => Some(source),
                        _ => None,
                    })
                    .expect("entry builds Option::Some");
                *src = register_count;
            }
            _ => {
                invalid.functions[invalid.entry].register_types[0] =
                    Type::Option(Box::new(Type::IntegerVariable(Span {
                        source: SourceId::new(u32::MAX - 1),
                        start: 0,
                        end: 0,
                    })));
            }
        }
        assert!(invalid.verify().is_err(), "case {case}");
        assert!(invalid.to_bytes().is_err(), "case {case}");
        assert!(invalid.execute_value().is_err(), "case {case}");
    }
}

#[test]
fn ordinary_direct_calls_keep_their_existing_instruction_path() {
    let module = compile("fn double(value: i32) -> i32 { value + value } double(37)").unwrap();
    assert_eq!(
        module.execute_value().unwrap().get_cloned::<i32>().ok(),
        Some(74)
    );
}
