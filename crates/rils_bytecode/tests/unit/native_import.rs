use super::*;

#[test]
fn native_slots_preserve_each_signature_in_compiled_full_and_stripped_images() {
    let source = include_str!("../fixtures/native_import_specializations.rils");
    let expected = crate::eval(source).unwrap();
    let compiled = compile(source).unwrap();
    let full = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let stripped = BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap()).unwrap();
    for image in [compiled, full, stripped] {
        for (owner, method) in [("Vec", "new"), ("Option", "map")] {
            let symbol = rils_builtins::builtin_member(owner, method)
                .unwrap()
                .native_symbol
                .unwrap();
            let signatures: Vec<_> = image
                .native_imports
                .iter()
                .filter(|i| i.symbol == symbol)
                .map(|i| &i.signature.return_type)
                .collect();
            assert_eq!(signatures.len(), 2, "{owner}::{method}");
            assert_ne!(signatures[0], signatures[1]);
        }
        let instance = image.instantiate();
        assert!(Rc::ptr_eq(&image.native_targets, &instance.native_targets));
        assert_eq!(instance.execute_value().unwrap(), expected);
    }
}

#[test]
fn host_capability_symbols_cannot_be_loaded_as_native_imports() {
    let module = compile("(-42i32).abs()").unwrap();
    for symbol in ["std::fs::read_to_string", "std::io::read_line"] {
        assert!(crate::runtime_builtins::LinkedNative::<BytecodeError>::resolve(symbol).is_none());
        let mut invalid = module.clone();
        invalid.native_imports[0].symbol = symbol.into();
        invalid.native_imports[0].signature =
            rils_frontend::standard_library::standard_function_signature(symbol).unwrap();
        assert!(
            invalid
                .verify()
                .unwrap_err()
                .message
                .contains("invalid native import")
        );
        assert!(invalid.to_bytes().is_err());
    }
}

#[test]
fn declared_method_import_checks_symbol_and_signature_on_load() {
    let module = compile("(-42i32).abs()").unwrap();
    let symbol = module.native_imports[0].symbol.clone();
    let index = module
        .native_imports
        .iter()
        .position(|import| import.symbol == symbol)
        .expect("the method uses its declared native symbol");
    module.verify().unwrap();
    assert_eq!(module.execute_value().unwrap().get_cloned::<i32>(), Ok(42));
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.execute_value().unwrap().get_cloned::<i32>(), Ok(42));

    let mut invalid_symbol = loaded.clone();
    invalid_symbol.native_imports[index].symbol = "core::clone::unknown_entry".into();
    let mut wrong_parameters = loaded.clone();
    wrong_parameters.native_imports[index].signature.parameters = Some(vec![Type::Bool]);
    let mut wrong_result = loaded.clone();
    wrong_result.native_imports[index].signature.return_type = Type::Bool;
    for invalid in [invalid_symbol, wrong_parameters, wrong_result] {
        assert!(
            invalid
                .verify()
                .unwrap_err()
                .message
                .contains("invalid native import")
        );
        assert!(invalid.to_bytes().is_err());
    }
}

#[test]
fn primitive_factory_imports_reject_nominal_and_wrong_primitive_witnesses() {
    let module = compile(include_str!("../fixtures/primitive_default/paths.rils")).unwrap();
    for owner in ["bool", "char", "()"] {
        let symbol = rils_builtins::builtin_member(owner, "default")
            .unwrap()
            .native_symbol
            .unwrap();
        let index = module
            .native_imports
            .iter()
            .position(|import| import.symbol == symbol)
            .unwrap();
        assert_eq!(
            module.native_imports[index].specialized_self_factory_type(),
            Type::from_primitive_name(owner).as_ref()
        );
        for ty in [
            Type::Unknown,
            Type::I32,
            Type::named(owner),
            Type::Variable("T".into()),
        ] {
            let mut invalid = module.clone();
            invalid.native_imports[index].signature.return_type = ty;
            assert!(invalid.verify().is_err(), "{owner}");
        }
        let mut invalid = module.clone();
        invalid.native_imports[index].signature.parameters = Some(vec![Type::Bool]);
        assert!(invalid.verify().is_err());
    }
}

#[test]
fn option_factory_imports_reject_erased_or_nominal_sum_witnesses() {
    let module = compile(include_str!("../fixtures/option_default/paths.rils")).unwrap();
    let symbol = rils_builtins::builtin_member("Option", "default")
        .unwrap()
        .native_symbol
        .unwrap();
    let indices = module
        .native_imports
        .iter()
        .enumerate()
        .filter_map(|(index, import)| (import.symbol == symbol).then_some(index))
        .collect::<Vec<_>>();
    assert_eq!(indices.len(), 2);
    for index in indices {
        assert!(
            module.native_imports[index]
                .specialized_self_factory_type()
                .is_some()
        );
        for ty in [
            Type::Unknown,
            Type::Option(Box::new(Type::Unknown)),
            Type::named("Option"),
            Type::Named {
                name: "Option".into(),
                arguments: vec![Type::I32],
            },
            Type::Named {
                name: "foreign::Option".into(),
                arguments: vec![Type::I32],
            },
            Type::Result(Box::new(Type::I32), Box::new(Type::String)),
        ] {
            let mut invalid = module.clone();
            invalid.native_imports[index].signature.return_type = ty;
            assert!(
                invalid.native_imports[index]
                    .specialized_self_factory_type()
                    .is_none()
            );
            assert!(
                invalid
                    .verify()
                    .unwrap_err()
                    .message
                    .contains("invalid native import")
            );
        }
        let mut invalid = module.clone();
        invalid.native_imports[index].signature.parameters = Some(vec![Type::I32]);
        assert!(
            invalid
                .verify()
                .unwrap_err()
                .message
                .contains("invalid native import")
        );
    }
}

#[test]
fn numeric_factory_imports_require_the_exact_declared_primitive_witness() {
    let module = compile(include_str!("../fixtures/numeric_defaults/imports.rils")).unwrap();
    assert_eq!(module.native_imports.len(), 14);
    module.verify().unwrap();
    for (index, import) in module.native_imports.iter().enumerate() {
        let (owner, _) = rils_builtins::native_member_owner(&import.symbol).unwrap();
        let expected = Type::from_primitive_name(owner.path).unwrap();
        assert_eq!(
            import.signature,
            FunctionSignature::fixed(vec![], expected.clone())
        );
        assert_eq!(import.specialized_self_factory_type(), Some(&expected));
        let wrong_width = if expected == Type::I32 {
            Type::from_primitive_name("u32").unwrap()
        } else {
            Type::I32
        };
        for result in [
            wrong_width,
            Type::Unknown,
            Type::Variable("T".into()),
            Type::named(owner.path),
            Type::Named {
                name: owner.path.into(),
                arguments: vec![Type::I32],
            },
            Type::named(format!("foreign::{}", owner.path)),
            Type::Reference {
                mutable: false,
                inner: Box::new(expected),
            },
        ] {
            let mut invalid = module.clone();
            invalid.native_imports[index].signature.return_type = result;
            assert!(
                invalid.native_imports[index]
                    .specialized_self_factory_type()
                    .is_none()
            );
            assert!(
                invalid
                    .verify()
                    .unwrap_err()
                    .message
                    .contains("invalid native import"),
                "{:?}",
                invalid.native_imports[index]
            );
        }
        for parameters in [None, Some(vec![Type::I32])] {
            let mut invalid = module.clone();
            invalid.native_imports[index].signature.parameters = parameters;
            assert!(
                invalid.native_imports[index]
                    .specialized_self_factory_type()
                    .is_none()
            );
            assert!(
                invalid
                    .verify()
                    .unwrap_err()
                    .message
                    .contains("invalid native import"),
                "{:?}",
                invalid.native_imports[index]
            );
        }
    }
}

#[test]
fn string_factory_imports_require_the_primitive_witness_and_no_arguments() {
    let symbol =
        rils_frontend::standard_library::empty_native_self_factory_symbol("string", "default")
            .unwrap();
    let source = include_str!("../fixtures/string_default/import.rils");
    let module = compile(source).unwrap();
    assert_eq!(module.native_imports.len(), 1);
    let import = &module.native_imports[0];
    assert_eq!(import.symbol, symbol);
    assert_eq!(
        import.signature,
        FunctionSignature::fixed(vec![], Type::String)
    );
    assert_eq!(import.specialized_self_factory_type(), Some(&Type::String));
    module.verify().unwrap();

    for result in [
        Type::Named {
            name: "string".into(),
            arguments: vec![],
        },
        Type::Named {
            name: "string".into(),
            arguments: vec![Type::I32],
        },
        Type::Named {
            name: "string".into(),
            arguments: vec![Type::Unknown],
        },
        Type::Named {
            name: "foreign::string".into(),
            arguments: vec![],
        },
        Type::Variable("T".into()),
        Type::Unknown,
        Type::I32,
        Type::Reference {
            mutable: false,
            inner: Box::new(Type::String),
        },
    ] {
        let mut invalid = module.clone();
        invalid.native_imports[0].signature.return_type = result;
        assert!(
            invalid.native_imports[0]
                .specialized_self_factory_type()
                .is_none()
        );
        assert!(
            invalid
                .verify()
                .unwrap_err()
                .message
                .contains("invalid native import"),
            "{:?}",
            invalid.native_imports[0]
        );
    }
    for parameters in [None, Some(vec![Type::String]), Some(vec![Type::Unknown])] {
        let mut invalid = module.clone();
        invalid.native_imports[0].signature.parameters = parameters;
        assert!(
            invalid.native_imports[0]
                .specialized_self_factory_type()
                .is_none()
        );
        assert!(
            invalid
                .verify()
                .unwrap_err()
                .message
                .contains("invalid native import"),
            "{:?}",
            invalid.native_imports[0]
        );
    }
    let mut invalid = module;
    invalid.native_imports[0].symbol = "foreign::string::default".into();
    assert!(
        invalid.native_imports[0]
            .specialized_self_factory_type()
            .is_none()
    );
    assert!(invalid.verify().is_err());
}

#[test]
fn self_factory_imports_require_complete_witnesses_and_exact_signatures() {
    for method in ["new", "default"] {
        let symbol =
            rils_frontend::standard_library::empty_native_self_factory_symbol("Vec", method)
                .unwrap();
        for (arguments, valid) in [
            (vec![Type::I32], true),
            (vec![Type::Variable("T".into())], false),
            (vec![], false),
            (vec![Type::I32, Type::Bool], false),
            (vec![Type::Unknown], false),
            (vec![Type::Option(Box::new(Type::Unknown))], false),
        ] {
            let import = BytecodeNativeImport {
                symbol: symbol.into(),
                signature: FunctionSignature::fixed(
                    vec![],
                    Type::Named {
                        name: "Vec".into(),
                        arguments,
                    },
                ),
            };
            assert_eq!(
                import.specialized_self_factory_type().is_some(),
                valid,
                "{method}: {:?}",
                import.signature
            );
            for parameters in [None, Some(vec![Type::I32])] {
                let mut invalid = import.clone();
                invalid.signature.parameters = parameters;
                assert!(invalid.specialized_self_factory_type().is_none());
            }
        }
    }
}

#[test]
fn verifier_rejects_erased_or_foreign_self_factory_results() {
    let source = include_str!("../fixtures/self_factory_imports.rils");
    let module = compile(source).unwrap();
    assert_eq!(module.native_imports.len(), 2);
    for index in 0..module.native_imports.len() {
        for result in [
            Type::Unknown,
            Type::Named {
                name: "Vec".into(),
                arguments: vec![Type::Unknown],
            },
            Type::Named {
                name: "foreign::Vec".into(),
                arguments: vec![Type::I32],
            },
            Type::Named {
                name: "HashSet".into(),
                arguments: vec![Type::I32],
            },
            Type::Named {
                name: "Vec".into(),
                arguments: vec![],
            },
        ] {
            let mut invalid = module.clone();
            invalid.native_imports[index].signature.return_type = result;
            assert!(
                invalid
                    .verify()
                    .unwrap_err()
                    .message
                    .contains("invalid native import"),
                "{:?}",
                invalid.native_imports[index]
            );
        }
    }
}

#[test]
fn callback_imports_require_declared_shapes_and_complete_result_witnesses() {
    for (owner, method, result, valid) in [
        ("Option", "map", Type::Option(Box::new(Type::String)), true),
        ("Option", "map", Type::Bool, false),
        (
            "Option",
            "map",
            Type::Option(Box::new(Type::Unknown)),
            false,
        ),
        (
            "Option",
            "or_else",
            Type::Option(Box::new(Type::String)),
            true,
        ),
        ("Option", "or_else", Type::Bool, false),
        (
            "Result",
            "map_err",
            Type::Result(Box::new(Type::I32), Box::new(Type::String)),
            true,
        ),
        (
            "Result",
            "map_err",
            Type::Result(Box::new(Type::I32), Box::new(Type::Unknown)),
            false,
        ),
        (
            "Result",
            "and_then",
            Type::Option(Box::new(Type::I32)),
            false,
        ),
        (
            "Option",
            "map",
            Type::Option(Box::new(Type::Variable("T".into()))),
            false,
        ),
    ] {
        let member = rils_builtins::builtin_member(owner, method).unwrap();
        let erased =
            rils_frontend::standard_library::erased_builtin_member_signature(member).unwrap();
        let concrete_parameters = match (owner, method) {
            ("Option", "map") => vec![
                Type::Option(Box::new(Type::I32)),
                Type::function(vec![Type::I32], Type::String),
            ],
            ("Option", "or_else") => vec![
                Type::Option(Box::new(Type::String)),
                Type::function(vec![], Type::Option(Box::new(Type::String))),
            ],
            ("Result", "map_err") => vec![
                Type::Result(Box::new(Type::I32), Box::new(Type::Bool)),
                Type::function(vec![Type::Bool], Type::String),
            ],
            ("Result", "and_then") => vec![
                Type::Result(Box::new(Type::I32), Box::new(Type::String)),
                Type::function(
                    vec![Type::I32],
                    Type::Result(Box::new(Type::I32), Box::new(Type::String)),
                ),
            ],
            _ => unreachable!(),
        };
        let import = BytecodeNativeImport {
            symbol: member.native_symbol.unwrap().into(),
            signature: FunctionSignature::fixed(concrete_parameters, result),
        };
        assert_eq!(
            import.valid_callback_specialization(&erased),
            valid,
            "{owner}::{method}: {:?}",
            import.signature
        );
        let mut invalid = import;
        invalid.signature.parameters = Some(vec![]);
        assert!(!invalid.valid_callback_specialization(&erased));
    }
}
