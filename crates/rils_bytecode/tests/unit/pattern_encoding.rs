use super::*;

#[test]
fn lowered_pattern_encoding_rejects_retired_opcodes_and_invalid_access_modes() {
    let mut writer = Writer::default();
    let mut canonical = CanonicalTypeTable::default();
    write_instruction(
        &mut writer,
        &mut canonical,
        &SpannedInstruction {
            instruction: Instruction::ProjectField {
                destination: 1,
                source: 0,
                type_id: 0,
                variant: Some(1),
                field: 0,
                access: MirFieldAccess::BorrowShared,
            },
            span: Span::default(),
        },
    )
    .unwrap();
    let bytes = writer.finish();
    for opcode in [35, 36, 52] {
        let mut retired = bytes.clone();
        retired[20] = opcode;
        let error = read_instruction(&mut Reader::new(&retired), &[])
            .err()
            .expect("retired pattern opcodes must not load");
        assert!(
            error.message.contains("invalid instruction opcode"),
            "{error}"
        );
    }
    for access in [3u8, 4, 255] {
        let mut invalid = bytes.clone();
        *invalid.last_mut().unwrap() = access;
        let error = read_instruction(&mut Reader::new(&invalid), &[])
            .err()
            .expect("invalid field access mode must not load");
        assert!(
            error.message.contains("invalid field access mode"),
            "{error}"
        );
    }
}

#[test]
fn external_images_validate_lowered_tag_and_projection_operands_without_symbol_strings() {
    let module = crate::image::compile(include_str!(
        "../fixtures/enum_pattern_identities/positional.rils"
    ))
    .unwrap();
    let enum_index = |name| {
        module
            .types
            .iter()
            .position(|ty| matches!(ty, RuntimeType::Enum(decl) if decl.name == name))
            .unwrap() as u32
    };
    let event = enum_index("Event");

    // Locate a ReadTag targeting `Event` in the serialized function stream.
    let mut probe_suffix = Vec::new();
    probe_suffix.extend(event.to_le_bytes());

    for image in [
        module.to_bytes().unwrap(),
        module.to_stripped_bytes().unwrap(),
    ] {
        let loaded = BytecodeModule::from_bytes(&image).unwrap();
        // Mutate a ReadTag type_id and verify external load rejects it.
        let mut bad_tag = loaded.clone();
        let tag_type = bad_tag
            .functions
            .iter_mut()
            .flat_map(|f| &mut f.instructions)
            .find_map(|op| match &mut op.instruction {
                Instruction::ReadTag { type_id, .. } if *type_id == event as usize => Some(type_id),
                _ => None,
            })
            .expect("positional enum match emits ReadTag");
        *tag_type = u32::MAX as usize;
        let error = BytecodeModule::from_bytes(&callable_verifier_image(&image, &bad_tag))
            .err()
            .expect("invalid ReadTag type_id must not load");
        assert!(
            error.message.contains("invalid read tag operands"),
            "{error}"
        );

        // Mutate a ProjectField variant/field and verify external load rejects it.
        for case in 0..3 {
            let mut bad_proj = loaded.clone();
            let (type_id, variant, field) = bad_proj
                .functions
                .iter_mut()
                .flat_map(|f| &mut f.instructions)
                .find_map(|op| match &mut op.instruction {
                    Instruction::ProjectField {
                        type_id,
                        variant,
                        field,
                        ..
                    } if *type_id == event as usize => Some((type_id, variant, field)),
                    _ => None,
                })
                .expect("positional enum match emits ProjectField");
            match case {
                0 => *type_id = u32::MAX as usize,
                1 => *variant = Some(u32::MAX as usize),
                _ => *field = 99,
            }
            let error = BytecodeModule::from_bytes(&callable_verifier_image(&image, &bad_proj))
                .err()
                .expect("invalid ProjectField must not load");
            assert!(
                error.message.contains("invalid field projection operands"),
                "{error}"
            );
        }
    }
}

#[test]
fn external_images_validate_project_element_operands() {
    let module = crate::image::compile(
        "fn sum(pair: &(i32, bool), arr: [i32; 2]) -> i32 {
            let a = match pair { (x, true) => *x, (_, false) => 0 };
            let b = match arr { [1, y] => y, [x, _] => x };
            a + b
        }
        let p = (5, true);
        sum(&p, [1, 7])",
    )
    .unwrap();
    for image in [
        module.to_bytes().unwrap(),
        module.to_stripped_bytes().unwrap(),
    ] {
        let loaded = BytecodeModule::from_bytes(&image).unwrap();
        for case in 0..2 {
            let mut bad = loaded.clone();
            let (index, access) = bad
                .functions
                .iter_mut()
                .flat_map(|f| &mut f.instructions)
                .find_map(|op| match &mut op.instruction {
                    Instruction::ProjectElement { index, access, .. }
                        if matches!(*access, MirFieldAccess::BorrowShared) =>
                    {
                        Some((index, access))
                    }
                    _ => None,
                })
                .expect("tuple/array match emits ProjectElement");
            match case {
                0 => *index = 99,
                _ => *access = MirFieldAccess::BorrowMut,
            }
            let error = BytecodeModule::from_bytes(&callable_verifier_image(&image, &bad))
                .err()
                .expect("invalid ProjectElement must not load");
            assert!(
                error
                    .message
                    .contains("invalid element projection operands"),
                "{error}"
            );
        }
    }
}

fn callable_verifier_image(original: &[u8], module: &BytecodeModule) -> Vec<u8> {
    let (sections, stripped) = decode_container(original).unwrap();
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
        write_function(&mut functions, &mut canonical, function, !stripped).unwrap();
    }
    let mut canonical_section = Writer::for_image(stripped);
    canonical.write(&mut canonical_section).unwrap();

    let canonical_bytes = canonical_section.finish();
    let native_import_bytes = native_imports.finish();
    let function_bytes = functions.finish();
    let mut map = sections;
    map.insert(SECTION_CANONICAL_TYPES, &canonical_bytes);
    map.insert(SECTION_NATIVE_IMPORTS, &native_import_bytes);
    map.insert(SECTION_FUNCTIONS, &function_bytes);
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
        .map(|id| (id, map[&id].to_vec())),
        stripped,
    )
    .unwrap()
}
