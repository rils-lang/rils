use super::*;
use rils_frontend::semantic::CallableKind;

fn external_image(original: &[u8], module: &BytecodeModule) -> Vec<u8> {
    let (mut sections, stripped) = decode_container(original).unwrap();
    let mut canonical = CanonicalTypeTable::default();
    let mut native_imports = Writer::for_image(stripped);
    native_imports
        .len(module.native_imports.len(), "native import table")
        .unwrap();
    for import in &module.native_imports {
        write_native_import(&mut native_imports, &mut canonical, import).unwrap();
    }
    let mut functions = Writer::for_image(stripped);
    functions.len(module.functions.len(), "functions").unwrap();
    for function in &module.functions {
        write_function(&mut functions, &mut canonical, function, true).unwrap();
    }
    let mut canonical_section = Writer::for_image(stripped);
    canonical.write(&mut canonical_section).unwrap();

    let canonical_bytes = canonical_section.finish();
    let native_import_bytes = native_imports.finish();
    let function_bytes = functions.finish();
    sections.insert(SECTION_CANONICAL_TYPES, &canonical_bytes);
    sections.insert(SECTION_NATIVE_IMPORTS, &native_import_bytes);
    sections.insert(SECTION_FUNCTIONS, &function_bytes);
    encode_container(
        [
            SECTION_MODULE,
            SECTION_IMPORTS,
            SECTION_CANONICAL_TYPES,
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
fn callable_capabilities_reject_invalid_parameter_metadata_in_memory_and_on_disk() {
    for case in 0..4 {
        let mut module = crate::image::compile("42").unwrap();
        let entry = &mut module.functions[module.entry];
        entry
            .parameter_capabilities
            .push(Some(CallableKind::Shared));
        if case > 0 {
            let param_ty = match case {
                1 => Type::Integer(IntegerType::I32),
                2 => Type::function(vec![Type::Unknown], Type::Unit),
                _ => Type::function(vec![], Type::Variable("T".into())),
            };
            entry.parameter_count = 1;
            entry.parameter_types.push(param_ty.clone());
            entry.local_count += 1;
            entry.local_mutability.push(false);
            entry.local_types.push(param_ty);
        }
        assert!(module.verify().is_err());
        assert!(module.to_bytes().is_err());
        if case <= 1 {
            let valid = crate::image::compile("42").unwrap();
            for original in [
                valid.to_bytes().unwrap(),
                valid.to_stripped_bytes().unwrap(),
            ] {
                assert!(BytecodeModule::from_bytes(&external_image(&original, &module)).is_err());
            }
        }
    }
}

#[test]
fn external_constructor_indices_are_verified_with_and_without_symbols() {
    let source = include_str!("../fixtures/native_records/indexed_symbols.rils");
    let mut module = crate::image::compile(source).unwrap();
    let originals = [
        module.to_bytes().unwrap(),
        module.to_stripped_bytes().unwrap(),
    ];
    let invalid_type = module.types.len();
    let type_id = module
        .functions
        .iter_mut()
        .flat_map(|f| &mut f.instructions)
        .find_map(|op| {
            if let Instruction::Construct { type_id, .. } = &mut op.instruction {
                Some(type_id)
            } else {
                None
            }
        })
        .unwrap();
    *type_id = invalid_type;
    for original in originals {
        let Err(error) = BytecodeModule::from_bytes(&external_image(&original, &module)) else {
            panic!("loaded a constructor with an invalid type index");
        };
        assert!(
            error.message.contains("invalid indexed construction"),
            "{error}"
        );
    }
}

#[test]
fn callable_capabilities_encoding_rejects_unknown_tags() {
    for tag in [4, 127, 255] {
        assert!(read_callable_kind(&mut Reader::new(&[tag])).is_err());
    }
    for (tag, kind) in [
        (0, None),
        (1, Some(CallableKind::Once)),
        (2, Some(CallableKind::Mut)),
        (3, Some(CallableKind::Shared)),
    ] {
        let mut writer = Writer::default();
        write_callable_kind(&mut writer, &kind).unwrap();
        assert_eq!(writer.finish(), [tag]);
        assert_eq!(read_callable_kind(&mut Reader::new(&[tag])).unwrap(), kind);
    }
}
