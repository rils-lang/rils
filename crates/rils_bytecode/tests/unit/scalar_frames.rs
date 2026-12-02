use super::*;

const SOURCE: &str = include_str!("../fixtures/scalar_frames.rils");

pub(super) fn generic(module: &BytecodeModule) -> BytecodeModule {
    let mut generic = module.clone();
    for function in &mut generic.functions {
        function.scalar_plan = None;
    }
    generic
}

pub(super) fn function<'a>(module: &'a BytecodeModule, name: &str) -> &'a BytecodeFunction {
    module.functions.iter().find(|f| f.name == name).unwrap()
}

fn int(value: i32) -> Value {
    crate::numeric::native_i32(value).into()
}

fn boolean(value: bool) -> Value {
    crate::value::native_bool(value).into()
}

#[test]
fn scalar_and_ordinary_calls_share_results_limits_and_source_spans() {
    let expected = crate::eval(SOURCE).unwrap();
    assert_eq!(expected, int(488));
    let compiled = compile(SOURCE).unwrap();
    for module in [
        compiled.clone(),
        BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap(),
        BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap()).unwrap(),
    ] {
        let ordinary = generic(&module);
        assert!(function(&module, "modular").scalar_plan.is_some());
        let mixed = function(&module, "mixed").scalar_plan.as_ref().unwrap();
        assert!(mixed.managed_locals.contains(&scalar::NO_SLOT));
        assert!(
            mixed
                .managed_locals
                .iter()
                .any(|&slot| slot != scalar::NO_SLOT)
        );
        assert_eq!(module.execute_value().unwrap(), expected);
        assert_eq!(ordinary.execute_value().unwrap(), expected);
        for depth in 0..4 {
            let limits = crate::ExecutionLimits::new(1000, depth);
            assert_eq!(
                module.execute_value_with_limits(limits),
                ordinary.execute_value_with_limits(limits)
            );
        }
        // Exercise every instruction budget up through the first successful return.
        let mut finished = false;
        for limit in 0..180 {
            let result = module.execute_value_with_limit(limit);
            assert_eq!(
                result,
                ordinary.execute_value_with_limit(limit),
                "budget {limit}"
            );
            if result.is_ok() {
                finished = true;
                break;
            }
        }
        assert!(finished);
    }
}

#[test]
fn scalar_operators_match_ordinary_results_and_checked_failures() {
    let module = compile(SOURCE).unwrap();
    let ordinary = generic(&module);
    let host = BytecodeHost::standard();
    for name in [
        "add", "sub", "mul", "div", "rem", "eq", "ne", "lt", "le", "gt", "ge",
    ] {
        assert!(function(&module, name).scalar_plan.is_some(), "{name}");
        for (a, b) in [
            (7, 3),
            (-7, 3),
            (0, 0),
            (i32::MAX, 1),
            (i32::MIN, -1),
            (i32::MIN, i32::MAX),
        ] {
            let call = |image: &BytecodeModule| {
                image.call_value_with_host_and_limit(name, vec![int(a), int(b)], &host, 100)
            };
            assert_eq!(call(&module), call(&ordinary), "{a} {name} {b}");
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
        assert!(function(&module, name).scalar_plan.is_some(), "{name}");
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
        for limit in 0..12 {
            let call = |image: &BytecodeModule| {
                image.call_value_with_host_and_limit(name, vec![int(a), int(b)], &host, limit)
            };
            assert_eq!(
                call(&module),
                call(&ordinary),
                "{name} at step budget {limit}"
            );
        }
    }
}

#[test]
fn host_arguments_require_the_standard_owned_descriptor() {
    let module = compile(SOURCE).unwrap();
    let echo = function(&module, "echo");
    let plan = echo.scalar_plan.as_ref().unwrap();
    assert!(plan.frame(&[boolean(true)]).is_some());
    let custom = Rc::new(crate::value::NativeType::new::<bool>(Type::Bool));
    let custom = Value::from(crate::value::NativeObject::new(custom, true).unwrap());
    for argument in [int(1), custom] {
        assert!(plan.frame(std::slice::from_ref(&argument)).is_none());
        let ordinary = generic(&module);
        assert_eq!(
            module.call_value("echo", vec![argument.clone()]),
            ordinary.call_value("echo", vec![argument])
        );
    }
}

#[test]
fn large_frames_and_shared_slots_keep_their_ordinary_execution() {
    let mut image = compile(SOURCE).unwrap();
    let probe = image
        .functions
        .iter_mut()
        .find(|f| f.name == "probe")
        .unwrap();
    assert!(probe.scalar_plan.is_some());
    probe.register_count = 4096;
    probe.register_types.resize(4096, Type::Unit);
    let loaded = BytecodeModule::from_bytes(&image.to_bytes().unwrap()).unwrap();
    assert!(function(&loaded, "probe").scalar_plan.is_none());
    assert_eq!(
        loaded.call_value("probe", vec![boolean(true)]).unwrap(),
        int(17)
    );

    let source = include_str!("../fixtures/module_initializers/static_data.rils");
    let instance = compile(source).unwrap().instantiate();
    assert!(function(&instance, "tick").scalar_plan.is_none());
    assert_eq!(
        instance.execute_value().unwrap(),
        crate::eval(source).unwrap()
    );
    assert_eq!(instance.call_value("tick", vec![]).unwrap(), int(43));
}

fn load_probe(template: &BytecodeModule, body: Vec<Instruction>) -> BytecodeModule {
    let mut image = template.clone();
    let probe = image
        .functions
        .iter_mut()
        .find(|f| f.name == "probe")
        .unwrap();
    probe.register_count = 4;
    probe.register_types = vec![Type::I32; 4];
    probe.local_count = 2;
    probe.local_mutability = vec![false, true];
    probe.local_types = vec![Type::Bool, Type::I32];
    probe.constants = vec![Constant::I32(17), Constant::Bool(false), Constant::I32(5)];
    probe.instructions = body
        .into_iter()
        .map(|instruction| SpannedInstruction {
            instruction,
            span: probe.span,
        })
        .collect();
    BytecodeModule::from_bytes(&image.to_bytes().unwrap()).unwrap()
}

#[test]
fn proof_intersects_incoming_paths_and_revisits_loop_headers() {
    use Instruction::*;
    let template = compile(SOURCE).unwrap();
    let conditional = load_probe(
        &template,
        vec![
            TakeLocal {
                destination: 0,
                local: 0,
            },
            Branch {
                condition: 0,
                then_target: 2,
                else_target: 4,
            },
            LoadConstant {
                destination: 1,
                constant: 0,
            },
            Jump { target: 4 },
            Return { source: 1 },
        ],
    );
    assert!(function(&conditional, "probe").scalar_plan.is_none());
    assert_eq!(
        conditional
            .call_value("probe", vec![boolean(true)])
            .unwrap(),
        int(17)
    );
    let error = conditional
        .call_value("probe", vec![boolean(false)])
        .unwrap_err();
    assert!(error.message.contains("empty register"), "{error}");

    // The first pass sees an integer. The backedge replaces it with a boolean.
    let backedge = load_probe(
        &template,
        vec![
            TakeLocal {
                destination: 0,
                local: 0,
            },
            LoadConstant {
                destination: 1,
                constant: 0,
            },
            Branch {
                condition: 0,
                then_target: 3,
                else_target: 6,
            },
            LoadConstant {
                destination: 1,
                constant: 1,
            },
            LoadConstant {
                destination: 0,
                constant: 1,
            },
            Jump { target: 2 },
            LoadConstant {
                destination: 2,
                constant: 0,
            },
            IntegerBinary {
                destination: 3,
                left: 1,
                right: 2,
                integer: IntegerType::I32,
                operator: BinaryOp::Add,
            },
            Return { source: 3 },
        ],
    );
    assert!(function(&backedge, "probe").scalar_plan.is_none());
    assert_eq!(
        backedge.call_value("probe", vec![boolean(false)]).unwrap(),
        int(34)
    );
    let error = backedge
        .call_value("probe", vec![boolean(true)])
        .unwrap_err();
    assert!(
        error.message.contains("typed integer operator expects i32"),
        "{error}"
    );
}

#[test]
fn a_branch_can_enter_the_binary_after_a_prepared_literal() {
    use Instruction::*;
    let image = load_probe(
        &compile(SOURCE).unwrap(),
        vec![
            TakeLocal {
                destination: 0,
                local: 0,
            },
            LoadConstant {
                destination: 1,
                constant: 0,
            },
            LoadConstant {
                destination: 2,
                constant: 0,
            },
            Branch {
                condition: 0,
                then_target: 4,
                else_target: 5,
            },
            LoadConstant {
                destination: 2,
                constant: 2,
            },
            IntegerBinary {
                destination: 3,
                left: 1,
                operator: BinaryOp::Add,
                right: 2,
                integer: IntegerType::I32,
            },
            Return { source: 3 },
        ],
    );
    assert!(function(&image, "probe").scalar_plan.is_some());
    let ordinary = generic(&image);
    let host = BytecodeHost::standard();
    for (flag, expected) in [(true, 22), (false, 34)] {
        assert_eq!(
            image.call_value("probe", vec![boolean(flag)]).unwrap(),
            int(expected)
        );
        for limit in 0..9 {
            let call = |module: &BytecodeModule| {
                module.call_value_with_host_and_limit("probe", vec![boolean(flag)], &host, limit)
            };
            assert_eq!(call(&image), call(&ordinary));
        }
    }
}

#[test]
fn verified_mixed_arithmetic_checks_managed_inputs_before_computing() {
    use Instruction::*;
    let template = compile(SOURCE).unwrap();
    for (left, expected) in [(2, "expects i32"), (1, "empty register")] {
        let image = load_probe(
            &template,
            vec![
                BorrowLocal {
                    destination: 0,
                    local: 0,
                    mutable: false,
                },
                Dereference {
                    destination: 1,
                    source: 0,
                },
                LoadConstant {
                    destination: 2,
                    constant: 0,
                },
                IntegerBinary {
                    destination: 3,
                    integer: IntegerType::I32,
                    left,
                    operator: BinaryOp::Add,
                    right: 1,
                },
                Return { source: 3 },
            ],
        );
        assert!(function(&image, "probe").scalar_plan.is_some());
        let call =
            |module: &BytecodeModule| module.call_value("probe", vec![boolean(true)]).unwrap_err();
        let error = call(&image);
        assert_eq!(error, call(&generic(&image)));
        assert!(error.message.contains(expected), "{error}");
    }
}

#[test]
fn scalar_proof_checks_consumed_registers_local_liveness_and_mutability() {
    use Instruction::*;
    let template = compile(SOURCE).unwrap();
    for (body, expected) in [
        (
            vec![
                LoadConstant {
                    destination: 0,
                    constant: 0,
                },
                IntegerBinary {
                    destination: 0,
                    left: 0,
                    right: 0,
                    integer: IntegerType::I32,
                    operator: BinaryOp::Add,
                },
                Return { source: 0 },
            ],
            "empty register",
        ),
        (
            vec![
                LoadConstant {
                    destination: 0,
                    constant: 0,
                },
                InitLocal {
                    local: 1,
                    source: 0,
                    module_slot: None,
                },
                DropLocal { local: 1 },
                TakeLocal {
                    destination: 0,
                    local: 1,
                },
                Return { source: 0 },
            ],
            "moved",
        ),
        (
            vec![
                LoadConstant {
                    destination: 0,
                    constant: 1,
                },
                StoreLocal {
                    local: 0,
                    source: 0,
                },
                LoadConstant {
                    destination: 0,
                    constant: 0,
                },
                Return { source: 0 },
            ],
            "immutable",
        ),
    ] {
        let image = load_probe(&template, body);
        assert!(function(&image, "probe").scalar_plan.is_none());
        let error = image.call_value("probe", vec![boolean(true)]).unwrap_err();
        assert!(error.message.contains(expected), "{error}");
    }
}
