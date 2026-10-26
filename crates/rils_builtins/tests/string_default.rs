use rils_builtins::{
    BuiltinMemberKind, TypePattern, builtin, native_implements, native_member_owner,
};
use rils_syntax::{ast::Stmt, lex, parser::parse_builtin_declarations};

macro_rules! source {
    ($($tokens:tt)*) => {
        const SOURCE: &str = rils_stdlib_macros::decl_rils_source! { $($tokens)* };
    };
}
rils_stdlib::string_definition!(source);

#[test]
fn string_default_has_one_real_trait_impl_and_a_receiver_free_member() {
    let declaration = builtin("string").unwrap();
    assert!(native_implements("string", "Default"));
    assert_eq!(
        declaration
            .trait_impls
            .iter()
            .filter(|implementation| {
                implementation.trait_name == "Default" && implementation.requirements.is_empty()
            })
            .count(),
        1
    );
    let member = declaration.member("default").unwrap();
    assert_eq!(member.kind, BuiltinMemberKind::AssociatedFunction);
    assert_eq!(member.trait_name, Some("Default"));
    assert_eq!(member.receiver, None);
    assert!(member.signature.unwrap().parameters.is_empty());
    assert_eq!(member.signature.unwrap().result, TypePattern::SelfType);
    let (owner, resolved) = native_member_owner(member.native_symbol.unwrap()).unwrap();
    assert_eq!(owner.path, "string");
    assert_eq!(resolved.trait_name, Some("Default"));

    let source = parse_builtin_declarations(lex(SOURCE).unwrap()).unwrap();
    let implementations = source
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::Impl {
                trait_name: Some(trait_name),
                methods,
                ..
            } if trait_name == "Default" => Some(methods),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(implementations.len(), 1);
    assert_eq!(implementations[0].len(), 1);
    assert_eq!(implementations[0][0].name, "default");
    assert!(implementations[0][0].parameters.is_empty());
    assert_eq!(
        implementations[0][0]
            .return_type
            .as_ref()
            .unwrap()
            .to_string(),
        "Self"
    );
}
