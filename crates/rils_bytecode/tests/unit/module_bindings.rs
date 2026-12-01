use super::*;

#[test]
fn verifier_checks_module_storage_declarations_and_aliases() {
    let module = compile("let n = 42; pub fn read() -> i32 { n } read()").unwrap();
    let entry = module.entry;
    let read = module
        .functions
        .iter()
        .position(|f| f.name == "read")
        .unwrap();
    for case in 0..5 {
        let mut invalid = module.clone();
        let op = invalid.functions[read]
            .instructions
            .iter_mut()
            .find(|op| matches!(op.instruction, Instruction::BindModuleLocal { .. }))
            .unwrap();
        let Instruction::BindModuleLocal { local, slot } = &mut op.instruction else {
            unreachable!()
        };
        let alias = *local;
        match case {
            0 => *slot = usize::MAX,
            1 => *local = usize::MAX,
            2 => invalid.functions[read].local_mutability[alias] = true,
            3 => {
                let mut extra = op.clone();
                extra.instruction = Instruction::DropLocal { local: alias };
                invalid.functions[read].instructions.push(extra);
            }
            _ => {
                let declaration = invalid.functions[entry]
                    .instructions
                    .iter()
                    .find(|op| {
                        matches!(
                            op.instruction,
                            Instruction::InitLocal {
                                module_slot: Some(_),
                                ..
                            }
                        )
                    })
                    .unwrap()
                    .clone();
                invalid.functions[entry].instructions.push(declaration);
            }
        }
        assert!(invalid.verify().is_err(), "accepted case {case}");
    }
}

#[test]
fn uncaptured_top_level_lets_keep_the_ordinary_local_encoding() {
    let module = compile("let n = 1; fn read(n: i32) -> i32 { n } read(n)").unwrap();
    for function in &module.functions {
        assert!(function.instructions.iter().all(|op| !matches!(
            op.instruction,
            Instruction::BindModuleLocal { .. }
                | Instruction::InitLocal {
                    module_slot: Some(_),
                    ..
                }
        )));
    }
}

#[test]
fn verifier_checks_static_data_before_loading() {
    let module =
        compile("const DATA: (i32, bool) = (1, true); pub fn read() -> i32 { DATA.0 }").unwrap();
    for case in 0..3 {
        let mut invalid = module.clone();
        match case {
            0 => invalid.data[0].ty = Type::I32,
            1 => invalid.data[0].mutable = true,
            _ => invalid.data.clear(),
        }
        assert!(invalid.verify().is_err(), "accepted case {case}");
        assert!(invalid.to_bytes().is_err(), "serialized case {case}");
    }
}
