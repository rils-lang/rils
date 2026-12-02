use super::*;

#[test]
fn record_patterns_lower_to_verified_tag_switch_and_field_projections() {
    let module = compile(include_str!(
        "../fixtures/enum_pattern_identities/slots.rils"
    ))
    .unwrap();
    let owner = module
        .types
        .iter()
        .position(|ty| matches!(ty, RuntimeType::Enum(e) if e.name == "Event"))
        .unwrap();
    let point = module
        .types
        .iter()
        .position(|ty| matches!(ty, RuntimeType::Struct(s) if s.name == "Point"))
        .unwrap();
    for stripped in [false, true] {
        let bytes = if stripped {
            module.to_stripped_bytes()
        } else {
            module.to_bytes()
        }
        .unwrap();
        let image = BytecodeModule::from_bytes(&bytes).unwrap();
        let function = image
            .functions
            .iter()
            .position(|f| f.name == "read")
            .unwrap();
        let ops = &image.functions[function].instructions;

        assert!(ops.iter().any(|op| matches!(
            op.instruction,
            Instruction::ReadTag { type_id, .. } if type_id == owner
        )));
        assert!(ops.iter().any(|op| matches!(
            &op.instruction,
            Instruction::SwitchTag { targets, .. } if targets.iter().any(|&(tag, _)| tag == 1)
        )));
        let enum_fields: Vec<usize> = ops
            .iter()
            .filter_map(|op| match op.instruction {
                Instruction::ProjectField {
                    type_id,
                    variant: Some(1),
                    field,
                    ..
                } if type_id == owner => Some(field),
                _ => None,
            })
            .collect();
        assert!(
            enum_fields.contains(&0) && enum_fields.contains(&1),
            "{enum_fields:?}"
        );

        let struct_fields: Vec<usize> = ops
            .iter()
            .filter_map(|op| match op.instruction {
                Instruction::ProjectField {
                    type_id,
                    variant: None,
                    field,
                    ..
                } if type_id == point => Some(field),
                _ => None,
            })
            .collect();
        // `Point { y, x: _ }` only projects field 1 (`y`) and skips the wildcard field 0 (`x`).
        assert_eq!(struct_fields, vec![1]);

        let proj_index = ops
            .iter()
            .position(|op| {
                matches!(
                    op.instruction,
                    Instruction::ProjectField {
                        type_id,
                        variant: Some(1),
                        ..
                    } if type_id == owner
                )
            })
            .unwrap();

        for case in 0..8 {
            let mut invalid = image.clone();
            let Instruction::ProjectField {
                destination,
                source,
                type_id,
                variant,
                field,
                ..
            } = &mut invalid.functions[function].instructions[proj_index].instruction
            else {
                unreachable!()
            };
            match case {
                0 => *type_id = usize::MAX,
                1 => *type_id = point, // struct cannot take Some(variant)
                2 => *variant = Some(usize::MAX),
                3 => *variant = Some(0), // unit variant has no fields
                4 => *variant = None,    // enum cannot omit variant
                5 => *field = 99,        // field out of bounds
                6 => *destination = usize::MAX,
                _ => *source = usize::MAX,
            }
            assert!(invalid.verify().is_err(), "accepted case {case}");
            assert!(invalid.to_bytes().is_err(), "serialized case {case}");
        }
    }
}

#[test]
fn enum_pattern_identities_verify_read_tag_switch_and_sum_projections() {
    let module = compile(include_str!(
        "../fixtures/enum_pattern_identities/positional.rils"
    ))
    .unwrap();
    let owner = |name: &str| {
        module
            .types
            .iter()
            .position(|ty| match ty {
                RuntimeType::Enum(e) => e.name == name,
                RuntimeType::Struct(s) => s.name == name,
            })
            .unwrap()
    };
    let event = owner("Event");
    let option = owner("Option");
    let other = module
        .types
        .iter()
        .position(|ty| matches!(ty, RuntimeType::Struct(_)))
        .unwrap();

    for bytes in [
        module.to_bytes().unwrap(),
        module.to_stripped_bytes().unwrap(),
    ] {
        let image = BytecodeModule::from_bytes(&bytes).unwrap();
        let function = image
            .functions
            .iter()
            .position(|f| f.name == "read")
            .unwrap();
        let ops = &image.functions[function].instructions;

        assert!(ops.iter().any(|op| matches!(
            op.instruction,
            Instruction::ReadTag { type_id, .. } if type_id == option
        )));
        assert!(ops.iter().any(|op| matches!(
            op.instruction,
            Instruction::ReadTag { type_id, .. } if type_id == event
        )));
        assert!(ops.iter().any(|op| matches!(
            op.instruction,
            Instruction::ProjectField {
                type_id,
                variant: Some(1),
                field: 0,
                ..
            } if type_id == option
        )));

        let read_tag_index = ops
            .iter()
            .position(|op| matches!(op.instruction, Instruction::ReadTag { .. }))
            .unwrap();
        for case in 0..4 {
            let mut invalid = image.clone();
            let Instruction::ReadTag {
                destination,
                source,
                type_id,
            } = &mut invalid.functions[function].instructions[read_tag_index].instruction
            else {
                unreachable!()
            };
            match case {
                0 => *type_id = usize::MAX,
                1 => *type_id = other, // struct is not an enum
                2 => *destination = usize::MAX,
                _ => *source = usize::MAX,
            }
            assert!(invalid.verify().is_err(), "ReadTag case {case}");
            assert!(invalid.to_bytes().is_err(), "ReadTag case {case}");
        }

        let switch_index = ops
            .iter()
            .position(|op| matches!(op.instruction, Instruction::SwitchTag { .. }))
            .unwrap();
        let len = ops.len();
        for case in 0..3 {
            let mut invalid = image.clone();
            let Instruction::SwitchTag {
                tag,
                targets,
                default,
            } = &mut invalid.functions[function].instructions[switch_index].instruction
            else {
                unreachable!()
            };
            match case {
                0 => *tag = usize::MAX,
                1 => targets[0].1 = len,
                _ => *default = len,
            }
            assert!(invalid.verify().is_err(), "SwitchTag case {case}");
            assert!(invalid.to_bytes().is_err(), "SwitchTag case {case}");
        }
    }
}
