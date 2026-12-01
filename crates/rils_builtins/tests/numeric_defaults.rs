use std::collections::{BTreeMap, HashSet};

use rils_builtins::{
    BuiltinKind, BuiltinMemberKind, TypePattern, builtin, native_implements, native_member_owner,
};
use rils_syntax::{Type, ast::Stmt, lex, parser::parse_builtin_declarations};

macro_rules! integer_source {
    ($($tokens:tt)*) => {
        const INTEGER_SOURCE: &str = rils_stdlib_macros::decl_rils_source! { $($tokens)* };
    };
}
macro_rules! float_source {
    ($($tokens:tt)*) => {
        const FLOAT_SOURCE: &str = rils_stdlib_macros::decl_rils_source! { $($tokens)* };
    };
}
rils_stdlib::integer_definition!(integer_source);
rils_stdlib::float_definition!(float_source);

#[test]
fn every_numeric_default_has_one_real_impl_and_an_exact_native_identity() {
    let mut source_impls = BTreeMap::new();
    for source in [INTEGER_SOURCE, FLOAT_SOURCE] {
        let program = parse_builtin_declarations(lex(source).unwrap()).unwrap();
        for statement in program.statements {
            let Stmt::Impl {
                target,
                generic_parameters,
                trait_name: Some(trait_name),
                methods,
                ..
            } = statement
            else {
                continue;
            };
            if trait_name != "Default" {
                continue;
            }
            assert!(
                generic_parameters.is_empty(),
                "{target}: leaked Rust template parameters"
            );
            assert_eq!(methods.len(), 1, "{target}");
            assert_eq!(methods[0].name, "default", "{target}");
            assert!(methods[0].parameters.is_empty(), "{target}");
            assert_eq!(methods[0].return_type.as_ref().unwrap().to_string(), "Self");
            let name = target.to_string();
            assert_eq!(Type::from_primitive_name(&name), Some(target));
            assert!(
                source_impls.insert(name, ()).is_none(),
                "duplicate numeric Default impl"
            );
        }
    }
    let mut symbols = HashSet::new();
    for name in [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        "f32", "f64",
    ] {
        assert!(
            source_impls.remove(name).is_some(),
            "{name}: missing source impl"
        );
        let declaration = builtin(name).unwrap();
        assert_eq!(declaration.kind, BuiltinKind::Primitive);
        assert!(declaration.type_parameters.is_empty());
        assert!(native_implements(name, "Default"));
        let implementations = declaration
            .trait_impls
            .iter()
            .filter(|implementation| implementation.trait_name == "Default")
            .collect::<Vec<_>>();
        assert_eq!(implementations.len(), 1, "{name}");
        assert!(
            implementations[0].requirements.is_empty(),
            "{name}: template bound leaked"
        );
        let member = declaration.member("default").unwrap();
        assert_eq!(member.trait_name, Some("Default"), "{name}");
        assert_eq!(member.kind, BuiltinMemberKind::AssociatedFunction);
        assert_eq!(member.receiver, None);
        assert!(member.type_parameters.is_empty());
        let signature = member.signature.unwrap();
        assert!(signature.parameters.is_empty());
        assert!(!signature.variadic);
        assert_eq!(signature.result, TypePattern::SelfType);
        let symbol = member.native_symbol.unwrap();
        assert!(
            symbols.insert(symbol),
            "{name}: shared owner symbol {symbol}"
        );
        let (owner, resolved) = native_member_owner(symbol).unwrap();
        assert!(std::ptr::eq(owner, declaration));
        assert!(std::ptr::eq(resolved, member));
    }
    assert!(
        source_impls.is_empty(),
        "unexpected primitive Default declarations"
    );
}
