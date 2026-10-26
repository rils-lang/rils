use rils_builtins::{
    BuiltinKind, BuiltinMemberKind, TypePattern, builtin, native_implements, native_member_owner,
};
use rils_syntax::{Type, ast::Stmt, lex, parser::parse_builtin_declarations};

#[test]
fn primitive_mappings_share_source_metadata_and_canonical_identity() {
    for (name, ty) in [
        ("bool", Type::Bool),
        ("char", Type::Char),
        ("()", Type::Unit),
    ] {
        let declaration = builtin(name).unwrap();
        assert_eq!(declaration.kind, BuiltinKind::Primitive);
        assert!(!declaration.opaque_native);
        assert!(declaration.type_parameters.is_empty());
        assert!(native_implements(name, "Default"));
        let member = declaration.member("default").unwrap();
        assert_eq!(member.kind, BuiltinMemberKind::AssociatedFunction);
        assert_eq!(member.trait_name, Some("Default"));
        assert!(member.native_bridge);
        assert!(!member.documentation.is_empty());
        let signature = member.signature.unwrap();
        assert!(signature.parameters.is_empty());
        assert_eq!(signature.result, TypePattern::SelfType);
        let (owner, resolved) = native_member_owner(member.native_symbol.unwrap()).unwrap();
        assert!(std::ptr::eq(owner, declaration) && std::ptr::eq(resolved, member));
        let program =
            parse_builtin_declarations(lex(declaration.source.unwrap()).unwrap()).unwrap();
        let implementations = program
            .statements
            .iter()
            .filter(|statement| {
                matches!(statement, Stmt::Impl { target, trait_name: Some(trait_name), methods, .. }
                if target == &ty && trait_name == "Default" && methods.len() == 1)
            })
            .count();
        assert_eq!(implementations, 1);
        assert!(!declaration.source.unwrap().contains("pub struct"));
    }
}
