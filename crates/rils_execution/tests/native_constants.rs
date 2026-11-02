use rils_builtins::{BUILTINS, BuiltinMemberKind};
use rils_execution::{Type, runtime_builtins::call_native_owned_symbol};

#[test]
fn every_declared_constant_has_a_typed_native_implementation() {
    let mut constants = 0;
    for owner in BUILTINS {
        for member in owner
            .members
            .iter()
            .filter(|member| member.kind == BuiltinMemberKind::Constant)
        {
            let symbol = member.native_symbol.expect("constant native symbol");
            let signature = member.signature.expect("constant accessor signature");
            assert!(signature.parameters.is_empty());
            assert_eq!(Some(signature.result), member.value_type);
            let value = call_native_owned_symbol(symbol, Vec::new(), &Default::default())
                .unwrap()
                .unwrap();
            let expected = rils_frontend::standard_library::resolve_type_pattern(signature.result);
            assert_eq!(Type::of_value(&value), Some(expected), "{symbol}");
            assert!(
                call_native_owned_symbol(symbol, vec![value], &Default::default())
                    .unwrap()
                    .is_err(),
                "{symbol}"
            );
            constants += 1;
        }
    }
    assert_eq!(constants, 12 * 3 + 2 * 7);
}
