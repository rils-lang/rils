use rils_builtins::{
    BuiltinMemberKind, TypePattern, builtin, native_implements, native_member_owner,
};
use rils_syntax::{Type, ast::Stmt, lex, parser::parse_builtin_declarations};

#[test]
fn option_default_source_metadata_and_native_identity_agree() {
    let declaration = builtin("Option").unwrap();
    assert!(native_implements("Option", "Default"));
    let implementation = declaration
        .trait_impls
        .iter()
        .find(|implementation| implementation.trait_name == "Default")
        .unwrap();
    assert!(implementation.requirements.is_empty());
    let member = declaration.member("default").unwrap();
    assert_eq!(member.trait_name, Some("Default"));
    assert_eq!(member.kind, BuiltinMemberKind::AssociatedFunction);
    assert_eq!(member.receiver, None);
    assert!(!member.documentation.is_empty());
    let signature = member.signature.unwrap();
    assert!(signature.parameters.is_empty());
    assert_eq!(signature.result, TypePattern::SelfType);
    let (owner, resolved) = native_member_owner(member.native_symbol.unwrap()).unwrap();
    assert!(std::ptr::eq(owner, declaration) && std::ptr::eq(resolved, member));
    let program = parse_builtin_declarations(lex(declaration.source.unwrap()).unwrap()).unwrap();
    let methods = program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::Impl {
                target: Type::Named { name: target, .. },
                trait_name: Some(name),
                methods,
                ..
            } if name == "Default" && target == "Option" => Some(methods),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(methods.len(), 1);
    assert_eq!(methods[0].len(), 1);
    assert_eq!(methods[0][0].name, "default");
    // Capability-only Clone stays on the language's Clone path.
    assert!(declaration.member("clone").is_none());
}
