use super::*;

const SOURCE: &str = include_str!("../fixtures/scalar_frames.rils");

fn int(value: i32) -> Value {
    crate::numeric::native_i32(value).into()
}

fn boolean(value: bool) -> Value {
    crate::value::native_bool(value).into()
}

#[test]
fn linear_frame_calls_match_interpreter_results_limits_and_source_spans() {
    let expected = crate::eval(SOURCE).unwrap();
    assert_eq!(expected, int(488));
    let compiled = compile(SOURCE).unwrap();
    for module in [
        compiled.clone(),
        BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap(),
        BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap()).unwrap(),
    ] {
        let linked = module.link_standard().unwrap();
        let modular = linked
            .frame_plan(linked.function_handle("modular").unwrap())
            .unwrap();
        assert_eq!(modular.drop_flag_words, 0);
        assert_eq!(modular.borrow_header_count, 0);
        let mixed_idx = module
            .functions
            .iter()
            .position(|f| f.name == "mixed")
            .unwrap();
        let mixed = &linked.frame_plans()[mixed_idx];
        assert!(mixed.drop_flag_words > 0);

        assert_eq!(module.execute_value().unwrap(), expected);
        for depth in 0..4 {
            let limits = crate::ExecutionLimits::new(1000, depth);
            let result = module.execute_value_with_limits(limits);
            if depth < 2 {
                assert!(result.is_err(), "depth {depth} should reject nested calls");
            } else {
                assert_eq!(result.unwrap(), expected);
            }
        }
        // Exercise step budgets monotonically up through the first successful return.
        let mut finished = false;
        for limit in 0..180 {
            let result = module.execute_value_with_limit(limit);
            if let Ok(value) = result {
                assert_eq!(value, expected);
                finished = true;
                break;
            }
        }
        assert!(finished);
    }
}

#[test]
fn scalar_operators_match_checked_results_and_error_spans() {
    let module = compile(SOURCE).unwrap();
    let host = BytecodeHost::standard();
    for (name, a, b, expected) in [
        ("add", 7, 3, Ok(int(10))),
        ("sub", 7, 3, Ok(int(4))),
        ("mul", 7, 3, Ok(int(21))),
        ("div", 7, 3, Ok(int(2))),
        ("rem", 7, 3, Ok(int(1))),
        ("div", -7, 3, Ok(int(-2))),
        ("rem", -7, 3, Ok(int(-1))),
        ("eq", 7, 3, Ok(boolean(false))),
        ("eq", 0, 0, Ok(boolean(true))),
        ("ne", 7, 3, Ok(boolean(true))),
        ("lt", -7, 3, Ok(boolean(true))),
        ("le", 0, 0, Ok(boolean(true))),
        ("gt", 7, 3, Ok(boolean(true))),
        ("ge", 7, 3, Ok(boolean(true))),
        ("add", i32::MAX, 1, Err("integer overflow")),
        ("sub", i32::MIN, 1, Err("integer overflow")),
        ("mul", i32::MIN, i32::MAX, Err("integer overflow")),
        ("div", 2, 0, Err("division by zero")),
        ("div", i32::MIN, -1, Err("integer overflow")),
        ("rem", 2, 0, Err("division by zero")),
        ("rem", i32::MIN, -1, Err("integer overflow")),
    ] {
        let actual = module.call_value_with_host_and_limit(name, vec![int(a), int(b)], &host, 100);
        match expected {
            Ok(val) => assert_eq!(actual.unwrap(), val, "{a} {name} {b}"),
            Err(msg) => {
                let err = actual.unwrap_err();
                assert!(err.message.contains(msg), "{a} {name} {b}: {err}");
            }
        }
    }
    for (name, args, expected) in [
        ("choose", vec![boolean(false), int(7), int(11)], int(7)),
        ("choose", vec![boolean(true), int(7), int(11)], int(11)),
        ("echo", vec![boolean(false)], boolean(false)),
        (
            "nothing",
            vec![crate::value::native_unit().into()],
            crate::value::native_unit().into(),
        ),
    ] {
        assert_eq!(module.call_value(name, args).unwrap(), expected);
    }
    for (name, a, b, message, expression) in [
        ("div", 2, 0, "division by zero", "a / b"),
        ("rem", i32::MIN, -1, "integer overflow", "a % b"),
        ("add", i32::MAX, 1, "integer overflow", "a + b"),
    ] {
        let err = module.call_value(name, vec![int(a), int(b)]).unwrap_err();
        assert!(err.message.contains(message), "{err}");
        assert_eq!(&SOURCE[err.span.start..err.span.end], expression);
    }
}

#[test]
fn host_arguments_validate_declared_types_and_large_frames() {
    let module = compile(SOURCE).unwrap();
    assert!(module.call_value("echo", vec![int(1)]).is_err());
    let custom = Rc::new(crate::value::NativeType::new::<bool>(Type::Bool));
    let custom = Value::from(crate::value::NativeObject::new(custom, true).unwrap());
    assert_eq!(
        module.call_value("echo", vec![custom]).unwrap(),
        boolean(true)
    );

    let mut image = compile(SOURCE).unwrap();
    let probe = image
        .functions
        .iter_mut()
        .find(|f| f.name == "probe")
        .unwrap();
    probe.register_count = 4096;
    probe.register_types.resize(4096, Type::Unit);
    let loaded = BytecodeModule::from_bytes(&image.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded.call_value("probe", vec![boolean(true)]).unwrap(),
        int(17)
    );

    let source = include_str!("../fixtures/module_initializers/static_data.rils");
    let instance = compile(source).unwrap().instantiate();
    assert_eq!(
        instance.execute_value().unwrap(),
        crate::eval(source).unwrap()
    );
    assert_eq!(instance.call_value("tick", vec![]).unwrap(), int(43));
}
