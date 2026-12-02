use super::*;
use rils_execution::Value;

#[path = "../../../tests/unit/callable_verifier.rs"]
mod callable_verifier;
#[path = "../../../tests/unit/layout_validation.rs"]
mod layout_validation;
#[path = "../../../tests/unit/pattern_encoding.rs"]
mod pattern_encoding;

fn replace_image_section(original: &[u8], section: u16, bytes: &[u8]) -> Vec<u8> {
    let (mut sections, stripped) = decode_container(original).unwrap();
    sections.insert(section, bytes);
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
fn rejects_unresolved_identity_scoped_inference_types() {
    let id = rils_frontend::ExprId {
        source: rils_frontend::SourceId::new(1),
        local: 2,
    };
    for ty in [Type::IntegerInference(id), Type::FloatInference(id)] {
        let error = write_type(&mut Writer::default(), &ty, 0)
            .expect_err("inference-only types must not enter bytecode");
        assert!(error.message.contains("unresolved inference type"));
    }
}

#[test]
fn round_trip_executes_the_same_module() {
    let module = crate::image::compile(
        r#"
            struct Pair { left: i32, right: i32 }
            struct CounterRange { current: i32, end: i32 }
            enum Choice { None, Some(i32), Named { value: i32 } }
            impl Iterator for CounterRange {
                type Item = i32;
                fn next(&mut self) -> Option<i32> {
                    if self.current < self.end {
                        let value = self.current;
                        let end = self.end;
                        *self = CounterRange { current: value + 1, end: end };
                        Some(value)
                    } else { None }
                }
            }
            fn calculate() -> i32 {
                let values = [1, 2, 3];
                let mut total = 0;
                for value in values { total = total + value; }
                for value in CounterRange { current: 1, end: 4 } {
                    total = total + value;
                }
                core::assert(total >= 0);
                let pair = Pair { left: total, right: 4 };
                match Choice::Named { value: pair.left } {
                    Choice::Named { value } => value + pair.right,
                    _ => 0,
                }
            }
            calculate()
        "#,
    )
    .expect("source compiles");
    let bytes = module.to_bytes().expect("module serializes");
    let loaded = BytecodeModule::from_bytes(&bytes).expect("module loads");
    let value = loaded.execute_value().expect("module runs");
    assert_eq!(value, Value::from(rils_execution::value::native_i32(16)));
}

#[test]
fn round_trip_preserves_source_ids_and_rejects_unknown_span_sources() {
    let source_id = SourceId::new(9);
    let tokens = crate::lexer::lex_with_source_id("1 / 0", source_id).unwrap();
    let program = crate::parser::parse(tokens).unwrap();
    let module = crate::image::compile_program_with_host_and_sources(
        &program,
        &crate::HostContract::new(),
        vec![SourceFile {
            id: source_id,
            name: "math.rils".into(),
        }],
    )
    .unwrap();
    let mut bytes = module.to_bytes().unwrap();
    let loaded = BytecodeModule::from_bytes(&bytes).unwrap();
    let error = loaded.execute_value().unwrap_err();
    assert_eq!(error.span.source, source_id);
    assert_eq!(loaded.source_name(source_id), Some("math.rils"));

    let section_count = u16::from_le_bytes(bytes[22..24].try_into().unwrap()) as usize;
    let directory_end = HEADER_LEN + section_count * DIRECTORY_ENTRY_LEN;
    let functions_entry = (0..section_count)
        .find_map(|index| {
            let start = HEADER_LEN + index * DIRECTORY_ENTRY_LEN;
            (u16::from_le_bytes(bytes[start..start + 2].try_into().unwrap()) == SECTION_FUNCTIONS)
                .then_some(start)
        })
        .unwrap();
    let functions_offset = u32::from_le_bytes(
        bytes[functions_entry + 4..functions_entry + 8]
            .try_into()
            .unwrap(),
    ) as usize;
    let mut reader = Reader::new(&bytes[functions_offset..]);
    let _function_count = reader.index().unwrap();
    let _name = reader.string().unwrap();
    let _exported = reader.bool().unwrap();
    let _constants = reader.collection(read_constant).unwrap();
    let _instruction_count = reader.index().unwrap();
    let instruction_source_offset = functions_offset + reader.position;
    bytes[instruction_source_offset..instruction_source_offset + 4]
        .copy_from_slice(&999_u32.to_le_bytes());
    let checksum = crc32(&bytes[directory_end..]);
    bytes[28..32].copy_from_slice(&checksum.to_le_bytes());
    let error = match BytecodeModule::from_bytes(&bytes) {
        Ok(_) => panic!("unknown span source should be rejected"),
        Err(error) => error,
    };
    assert!(error.message.contains("unknown source"));
}

#[test]
fn rejects_corrupted_payload() {
    let module = crate::image::compile("1 + 2").expect("source compiles");
    let mut bytes = module.to_bytes().expect("module serializes");
    *bytes.last_mut().expect("payload exists") ^= 0xff;
    let error = BytecodeModule::from_bytes(&bytes)
        .err()
        .expect("corruption rejected");
    assert!(error.message.contains("checksum"));
}

#[test]
fn rejects_invalid_instruction_after_checksum_is_updated() {
    let module = crate::image::compile("1 + 2").expect("source compiles");
    let mut bytes = module.to_bytes().expect("module serializes");
    let section_count = u16::from_le_bytes(bytes[22..24].try_into().unwrap()) as usize;
    let directory_end = HEADER_LEN + section_count * DIRECTORY_ENTRY_LEN;
    let functions_entry = (0..section_count)
        .find_map(|index| {
            let start = HEADER_LEN + index * DIRECTORY_ENTRY_LEN;
            (u16::from_le_bytes(bytes[start..start + 2].try_into().unwrap()) == SECTION_FUNCTIONS)
                .then_some(start)
        })
        .unwrap();
    let functions_offset = u32::from_le_bytes(
        bytes[functions_entry + 4..functions_entry + 8]
            .try_into()
            .unwrap(),
    ) as usize;
    // Skip function count, name, exported flag, constants, then overwrite the first opcode.
    let mut reader = Reader::new(&bytes[functions_offset..]);
    let _function_count = reader.index().unwrap();
    let _name = reader.string().unwrap();
    let _exported = reader.bool().unwrap();
    let constants = reader.collection(read_constant).unwrap();
    assert!(!constants.is_empty());
    let _instruction_count = reader.index().unwrap();
    let _span = reader.span().unwrap();
    let opcode_offset = functions_offset + reader.position;
    bytes[opcode_offset] = 0xff;
    let checksum = crc32(&bytes[directory_end..]);
    bytes[28..32].copy_from_slice(&checksum.to_le_bytes());
    let error = BytecodeModule::from_bytes(&bytes)
        .err()
        .expect("invalid opcode rejected");
    assert!(error.message.contains("opcode"));
}

#[test]
fn retired_opcodes_require_recompilation() {
    let instruction = SpannedInstruction {
        instruction: Instruction::CallNative {
            destination: 1,
            import: 2,
            arguments: vec![3],
        },
        span: Span::default(),
    };
    let mut writer = Writer::default();
    let mut canonical = CanonicalTypeTable::default();
    write_instruction(&mut writer, &mut canonical, &instruction).unwrap();
    let mut bytes = writer.finish();
    // A serialized span occupies 20 bytes before the instruction opcode.
    for opcode in [17, 23, 24, 25, 35, 36, 43, 45, 47, 52] {
        bytes[20] = opcode;
        let error = read_instruction(&mut Reader::new(&bytes), &[])
            .err()
            .expect("retired opcode must be rejected");
        assert!(error.message.contains("invalid instruction opcode"));
    }
}

#[test]
fn rejects_excessive_register_allocation_before_execution() {
    let module = crate::image::compile("1 + 2").expect("source compiles");
    let mut bytes = module.to_bytes().expect("module serializes");
    let (sections, _) = decode_container(&bytes).unwrap();
    let canonical =
        read_canonical_types(&mut Reader::new(sections[&SECTION_CANONICAL_TYPES])).unwrap();
    let section_count = u16::from_le_bytes(bytes[22..24].try_into().unwrap()) as usize;
    let directory_end = HEADER_LEN + section_count * DIRECTORY_ENTRY_LEN;
    let functions_entry = (0..section_count)
        .find_map(|index| {
            let start = HEADER_LEN + index * DIRECTORY_ENTRY_LEN;
            (u16::from_le_bytes(bytes[start..start + 2].try_into().unwrap()) == SECTION_FUNCTIONS)
                .then_some(start)
        })
        .unwrap();
    let functions_offset = u32::from_le_bytes(
        bytes[functions_entry + 4..functions_entry + 8]
            .try_into()
            .unwrap(),
    ) as usize;
    let mut reader = Reader::new(&bytes[functions_offset..]);
    let _function_count = reader.index().unwrap();
    let _name = reader.string().unwrap();
    let _exported = reader.bool().unwrap();
    let _constants = reader.collection(read_constant).unwrap();
    let _instructions = reader
        .collection(|r| read_instruction(r, &canonical))
        .unwrap();
    let register_count_offset = functions_offset + reader.position;
    bytes[register_count_offset..register_count_offset + 4]
        .copy_from_slice(&((MAX_REGISTERS_PER_FUNCTION as u32) + 1).to_le_bytes());
    let checksum = crc32(&bytes[directory_end..]);
    bytes[28..32].copy_from_slice(&checksum.to_le_bytes());

    let error = BytecodeModule::from_bytes(&bytes)
        .err()
        .expect("excessive register allocation rejected");
    assert!(error.message.contains("register count"));
}

#[test]
fn canonical_type_table_rejects_cycles_unknown_ids_and_exponential_dag_expansion() {
    // 1. Forward / self-referential child index (cycle) is rejected.
    let mut cyclic = Writer::default();
    cyclic.len(1, "canonical type table").unwrap();
    cyclic.u8(11); // Option(id = 0) -> self-reference!
    cyclic.index(0, "child").unwrap();
    let error = read_canonical_types(&mut Reader::new(&cyclic.finish())).unwrap_err();
    assert!(error.message.contains("must precede its parent"), "{error}");

    // 2. Billion-laughs DAG expansion (each Tuple duplicates previous node twice -> 2^N nodes).
    let mut dag = Writer::default();
    dag.len(20, "canonical type table").unwrap();
    dag.u8(0); // id 0 = Unit (weight 1)
    for id in 1..20usize {
        dag.u8(6); // Tuple([id-1, id-1]) -> weight = 2^id + ...
        dag.indices(&[id - 1, id - 1]).unwrap();
    }
    let error = read_canonical_types(&mut Reader::new(&dag.finish())).unwrap_err();
    assert!(
        error.message.contains("expanded size exceeds limit"),
        "{error}"
    );

    // 3. Non-concrete types cannot be interned into CanonicalTypeTable.
    let mut table = CanonicalTypeTable::default();
    for invalid in [
        Type::Unknown,
        Type::Variable("T".into()),
        Type::IntegerVariable(Span::default()),
    ] {
        assert!(table.intern(&invalid).is_err(), "{invalid}");
    }
}
