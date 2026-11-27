use super::*;

#[test]
fn scalar_loop_has_no_unit_loads_or_moves() {
    let source = include_str!("../fixtures/mir_results/modular_loop.rils");
    let module = compile(source).unwrap();
    let body = module
        .functions
        .iter()
        .find(|function| {
            function.instructions.iter().any(|instruction| {
                matches!(instruction.instruction, Instruction::IntegerBinary { .. })
            })
        })
        .expect("the script contains a typed integer loop");
    assert!(
        body.instructions
            .iter()
            .all(|instruction| match instruction.instruction {
                Instruction::LoadConstant { constant, .. } =>
                    !matches!(body.constants[constant], Constant::Unit),
                Instruction::Move { .. } => false,
                _ => true,
            })
    );
    let expected = (0..10).fold(1, |x, _| (x * 17 + 11) % 1_000_003);
    assert_eq!(
        module.execute_value().unwrap().get_cloned::<i32>(),
        Ok(expected)
    );
}

#[test]
fn discarded_and_observed_results_match_the_interpreter() {
    for (source, expected) in [
        (include_str!("../fixtures/mir_results/values.rils"), 42),
        (include_str!("../fixtures/mir_results/leases.rils"), 42),
        (
            include_str!("../fixtures/mir_results/owned_results.rils"),
            42,
        ),
    ] {
        assert_eq!(
            crate::eval(source).unwrap().get_cloned::<i32>(),
            Ok(expected)
        );
        let module = compile(source).unwrap();
        for image in [
            module.to_bytes().unwrap(),
            module.to_stripped_bytes().unwrap(),
        ] {
            let loaded = BytecodeModule::from_bytes(&image).unwrap();
            assert_eq!(
                loaded.execute_value().unwrap().get_cloned::<i32>(),
                Ok(expected)
            );
        }
    }
}

#[test]
fn discarded_break_value_still_reports_evaluation_errors() {
    let source = include_str!("../fixtures/mir_results/discarded_error.rils");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let error = loaded.execute_value().unwrap_err();
    assert!(error.message.contains("division by zero"), "{error}");
    assert_eq!(
        &source[error.span.start..error.span.end],
        "42 / denominator"
    );
    assert!(
        crate::eval(source)
            .unwrap_err()
            .to_string()
            .contains("division by zero")
    );
}
