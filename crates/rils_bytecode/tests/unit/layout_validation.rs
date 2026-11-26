use super::*;

fn named(name: &str, arguments: Vec<Type>) -> Type {
    Type::Named {
        name: name.into(),
        arguments,
    }
}

fn record<'a>(module: &'a mut BytecodeModule, name: &str) -> &'a mut StructType {
    module
        .types
        .iter_mut()
        .find_map(|ty| match ty {
            RuntimeType::Struct(definition) if definition.name == name => {
                Some(Rc::get_mut(definition).unwrap())
            }
            _ => None,
        })
        .unwrap()
}

fn enumeration<'a>(module: &'a mut BytecodeModule, name: &str) -> &'a mut EnumType {
    module
        .types
        .iter_mut()
        .find_map(|ty| match ty {
            RuntimeType::Enum(definition) if definition.name == name => {
                Some(Rc::get_mut(definition).unwrap())
            }
            _ => None,
        })
        .unwrap()
}

// Rewrite only the external type section, preserving valid offsets and checksum.
// This deliberately bypasses to_bytes(), which must reject the mutated module.
fn external_image(original: &[u8], module: &BytecodeModule) -> Vec<u8> {
    let (mut sections, stripped) = decode_container(original).unwrap();
    let mut types = Writer::default();
    types.collection(&module.types, write_runtime_type).unwrap();
    let types = types.finish();
    sections.insert(SECTION_TYPES, &types);
    encode_container(
        [
            SECTION_MODULE,
            SECTION_IMPORTS,
            SECTION_NATIVE_IMPORTS,
            SECTION_TYPES,
            SECTION_ITERATORS,
            SECTION_FUNCTIONS,
            SECTION_SOURCES,
            SECTION_TRAIT_IMPLEMENTATIONS,
        ]
        .map(|id| (id, sections[&id].to_vec())),
        stripped,
    )
    .unwrap()
}

#[test]
fn host_capability_record_and_enum_schemas_are_verified_against_the_declarations() {
    let original = crate::image::compile("42").unwrap().to_bytes().unwrap();
    for case in 0..4 {
        let mut module = BytecodeModule::from_bytes(&original).unwrap();
        match case {
            0 => record(&mut module, "std::io::Error").fields[1].type_annotation = Type::Bool,
            1 => record(&mut module, "std::io::Error").fields.swap(0, 1),
            2 => enumeration(&mut module, "std::io::ErrorKind")
                .variants
                .swap(0, 1),
            _ => {
                enumeration(&mut module, "std::io::ErrorKind")
                    .variants
                    .pop();
            }
        }
        assert!(module.verify().is_err(), "case {case}");
        assert!(module.to_bytes().is_err(), "case {case}");
        assert!(
            BytecodeModule::from_bytes(&external_image(&original, &module)).is_err(),
            "case {case}"
        );
    }
}

#[test]
fn external_layout_tables_are_verified_before_loading_exporting_or_execution() {
    let source = include_str!("../fixtures/recursive_layouts/external_table.rils");
    let original = crate::image::compile(source).unwrap().to_bytes().unwrap();
    for case in 0..16 {
        let mut module = BytecodeModule::from_bytes(&original).unwrap();
        let growing = named(
            "Growing",
            vec![Type::Tuple(vec![Type::Variable("T".into())])],
        );
        let expected = match case {
            0..=4 => {
                record(&mut module, "Growing").fields[0].type_annotation = match case {
                    0 => growing,
                    1 => Type::Option(Box::new(growing)),
                    2 => named("Option", vec![growing]),
                    3 => named("Wrap", vec![growing]),
                    _ => Type::Array {
                        element: Box::new(growing),
                        length: 1,
                    },
                };
                "infinite inline size"
            }
            5 => {
                let definition = record(&mut module, "Node");
                definition.fields[0].type_annotation = Type::named("Node");
                definition.opaque_native = true;
                "infinite inline size"
            }
            6..=8 => {
                let definition = enumeration(&mut module, "Choice");
                let recursive = named("Choice", vec![Type::Variable("T".into())]);
                if case == 7 {
                    let EnumVariant::Record { fields, .. } = &mut definition.variants[2] else {
                        unreachable!()
                    };
                    fields[0].type_annotation = Type::Option(Box::new(recursive));
                } else {
                    let EnumVariant::Tuple { fields, .. } = &mut definition.variants[1] else {
                        unreachable!()
                    };
                    fields[0] = if case == 6 {
                        recursive
                    } else {
                        Type::named("Cross")
                    };
                }
                "infinite inline size"
            }
            9 => {
                let duplicate = module
                    .types
                    .iter()
                    .find(|ty| matches!(ty, RuntimeType::Struct(d) if d.name == "Node"))
                    .unwrap()
                    .clone();
                module.types.push(duplicate);
                "duplicate layout declaration"
            }
            10 => {
                enumeration(&mut module, "Choice").name = "Node".into();
                "duplicate layout declaration"
            }
            11 => {
                record(&mut module, "Box").opaque_native = false;
                "does not match the standard library"
            }
            12 => {
                record(&mut module, "Range").generic_parameters[0].name = "Other".into();
                "does not match the standard library"
            }
            13 => {
                enumeration(&mut module, "Option").variants.pop();
                "does not match the standard library"
            }
            14 => {
                record(&mut module, "Box").fields.push(NamedField {
                    name: "injected".into(),
                    type_annotation: Type::I32,
                    span: Span::default(),
                });
                "does not match the standard library"
            }
            _ => {
                record(&mut module, "Box").generic_parameters[0]
                    .bounds
                    .push(Type::named("Copy"));
                "does not match the standard library"
            }
        };
        for error in [
            module.verify().unwrap_err().to_string(),
            module.to_bytes().unwrap_err().to_string(),
            module.execute_value().unwrap_err().to_string(),
            BytecodeModule::from_bytes(&external_image(&original, &module))
                .err()
                .expect("external image must fail")
                .to_string(),
        ] {
            assert!(error.contains(expected), "case {case}: {error}");
        }
    }
}
