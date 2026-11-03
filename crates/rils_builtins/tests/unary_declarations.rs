use rils_builtins::{BuiltinMemberKind, ReceiverMode, TypePattern, builtin, native_implements};

#[test]
fn unary_capabilities_members_and_associated_outputs_agree() {
    for ty in [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        "f32", "f64", "bool", "char", "()",
    ] {
        let declaration = builtin(ty).unwrap();
        for (trait_name, method, enabled) in [
            ("Neg", "neg", ty.starts_with('i') || ty.starts_with('f')),
            (
                "Not",
                "not",
                ty.starts_with('i') || ty.starts_with('u') || ty == "bool",
            ),
        ] {
            assert_eq!(
                native_implements(ty, trait_name),
                enabled,
                "{ty}: {trait_name}"
            );
            let member = declaration
                .members
                .iter()
                .find(|member| member.name == method && member.trait_name == Some(trait_name));
            assert_eq!(member.is_some(), enabled, "{ty}: {method}");
            if let Some(member) = member {
                assert_eq!(member.kind, BuiltinMemberKind::Method);
                assert_eq!(member.receiver, Some(ReceiverMode::Owned));
                assert!(member.native_bridge && member.native_symbol.is_some());
                assert!(!member.documentation.is_empty());
                let signature = member.signature.unwrap();
                assert!(signature.parameters.is_empty());
                assert_eq!(signature.result, TypePattern::SelfType);
                let implementation = declaration
                    .trait_impls
                    .iter()
                    .find(|item| item.trait_name == trait_name)
                    .unwrap();
                assert_eq!(
                    implementation.associated_types,
                    &[("Output", TypePattern::SelfType)]
                );
            }
        }
    }
}
