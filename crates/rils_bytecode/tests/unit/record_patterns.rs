use super::*;
use rils_frontend::semantic::VariantId;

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

#[test]
fn enum_pattern_identities_verify_unit_tuple_and_prepared_sum_projections() {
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
    let variant = |owner, index, native, fields| HirPattern::Variant {
        id: VariantId {
            owner,
            index,
            native,
        },
        fields,
    };
    use rils_builtins::SumBranch;
    let nested = |child| variant(option, 1, Some(SumBranch::Some), Some(vec![child]));

    for bytes in [
        module.to_bytes().unwrap(),
        module.to_stripped_bytes().unwrap(),
    ] {
        let image = BytecodeModule::from_bytes(&bytes).unwrap();
        let ops = &image
            .functions
            .iter()
            .find(|f| f.name == "read")
            .unwrap()
            .instructions;
        let patterns = ops
            .iter()
            .filter_map(|op| match &op.instruction {
                Instruction::MatchPattern { pattern, .. } => Some(pattern.as_ref()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let children = patterns
            .iter()
            .filter_map(|p| {
                let HirPattern::Variant {
                    id,
                    fields: Some(children),
                } = p
                else {
                    return None;
                };
                assert_eq!(
                    (id.owner, id.index, id.native),
                    (option, 1, Some(SumBranch::Some))
                );
                let [HirPattern::Variant { id, fields }] = children.as_slice() else {
                    return None;
                };
                assert_eq!((id.owner, id.native), (event, None));
                Some((id.index, fields.as_ref().map(Vec::len)))
            })
            .collect::<Vec<_>>();
        for expected in [(0, None), (1, Some(2)), (2, Some(0))] {
            assert!(children.contains(&expected), "{children:?}");
        }
        for malformed in [
            variant(usize::MAX, 0, None, None),
            variant(other, 0, None, None),
            variant(event, usize::MAX, None, None),
            variant(event, 3, None, None),
            variant(event, 2, None, None),
            variant(event, 0, None, Some(vec![])),
            variant(event, 1, None, Some(vec![HirPattern::Wildcard])),
            variant(event, 0, Some(SumBranch::None), None),
            variant(option, 0, None, None),
            variant(
                option,
                1,
                Some(SumBranch::Err),
                Some(vec![HirPattern::Wildcard]),
            ),
            variant(
                option,
                1,
                Some(SumBranch::Some),
                Some(vec![HirPattern::Binding(usize::MAX)]),
            ),
        ] {
            let mut image = image.clone();
            let op = image
                .functions
                .iter_mut()
                .flat_map(|f| &mut f.instructions)
                .find_map(|op| match &mut op.instruction {
                    Instruction::MatchPattern {
                        bind: true,
                        pattern,
                        ..
                    } => Some(pattern),
                    _ => None,
                })
                .unwrap();
            *op = Rc::new(nested(malformed));
            assert!(image.verify().is_err());
            assert!(image.to_bytes().is_err());
        }
    }
}
