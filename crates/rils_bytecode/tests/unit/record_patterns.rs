use super::*;

#[test]
fn record_patterns_encode_declaration_order_and_validate_every_nested_slot() {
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
        let instruction = image.functions[function]
            .instructions
            .iter()
            .position(|op| matches!(op.instruction, Instruction::MatchPattern { bind: true, .. }))
            .unwrap();
        let Instruction::MatchPattern { pattern, .. } =
            &image.functions[function].instructions[instruction].instruction
        else {
            unreachable!()
        };
        let HirPattern::Record {
            owner: actual,
            variant,
            fields,
        } = pattern.as_ref()
        else {
            unreachable!()
        };
        assert_eq!((*actual, *variant), (owner, Some(1)));
        assert_eq!([fields[0].0, fields[1].0], [1, 0]);
        let HirPattern::Record {
            owner: actual,
            variant,
            fields,
        } = &fields[1].1
        else {
            panic!("nested struct")
        };
        assert_eq!((*actual, *variant), (point, None));
        assert_eq!([fields[0].0, fields[1].0], [1, 0]);

        for case in 0..10 {
            let mut invalid = image.clone();
            let Instruction::MatchPattern { pattern, .. } =
                &mut invalid.functions[function].instructions[instruction].instruction
            else {
                unreachable!()
            };
            let HirPattern::Record {
                owner: ty,
                variant,
                fields,
            } = Rc::make_mut(pattern)
            else {
                unreachable!()
            };
            match case {
                0 => *ty = usize::MAX,
                1 => *ty = point,
                2 => *variant = Some(usize::MAX),
                3 => *variant = Some(0), // unit
                4 => *variant = Some(2), // tuple
                5 => *variant = None,
                6 => fields[0].0 = fields[1].0,
                7 => {
                    fields.pop();
                }
                8 => fields[0].0 = fields.len(),
                _ => {
                    let HirPattern::Record { fields, .. } = &mut fields[1].1 else {
                        unreachable!()
                    };
                    fields[0].0 = fields[1].0;
                }
            }
            assert!(invalid.verify().is_err(), "accepted case {case}");
            assert!(invalid.to_bytes().is_err(), "serialized case {case}");
        }
    }
}
