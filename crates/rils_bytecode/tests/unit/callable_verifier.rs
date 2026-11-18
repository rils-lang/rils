use super::*;
use rils_frontend::semantic::CallableKind;

fn external_image(module: &BytecodeModule) -> Vec<u8> {
    let original = crate::image::compile("42").unwrap().to_bytes().unwrap();
    let mut sections = decode_container(&original).unwrap();
    let mut functions = Writer::default();
    functions
        .collection(&module.functions, write_function)
        .unwrap();
    let functions = functions.finish();
    sections.insert(SECTION_FUNCTIONS, &functions);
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
            entry.parameter_count = 1;
            entry.parameter_types.push(Some(match case {
                1 => Type::Integer(IntegerType::I32),
                2 => Type::function(vec![Type::Unknown], Type::Unit),
                _ => Type::function(vec![], Type::Variable("T".into())),
            }));
            entry.local_count += 1;
            entry.local_mutability.push(false);
        }
        assert!(module.verify().is_err());
        assert!(module.to_bytes().is_err());
        assert!(BytecodeModule::from_bytes(&external_image(&module)).is_err());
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
