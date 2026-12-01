use rils_builtins::{TypePattern, builtin, native_implements, native_member_owner};
use rils_syntax::{ast::Stmt, lex, parser::parse_builtin_declarations};

#[test]
fn collection_default_source_and_call_metadata_share_the_real_trait_impl() {
    for (name, parameters) in [
        ("Vec", &["T"][..]),
        ("VecDeque", &["T"][..]),
        ("BinaryHeap", &["T"][..]),
        ("HashMap", &["K", "V"][..]),
        ("HashSet", &["T"][..]),
        ("BTreeMap", &["K", "V"][..]),
        ("BTreeSet", &["T"][..]),
    ] {
        let declaration = builtin(name).unwrap();
        assert!(native_implements(declaration.path, "Default"), "{name}");
        let implementation = declaration
            .trait_impls
            .iter()
            .find(|implementation| implementation.trait_name == "Default")
            .unwrap();
        assert!(implementation.requirements.is_empty(), "{name}");
        let member = declaration.member("default").expect("Default method");
        assert_eq!(member.trait_name, Some("Default"), "{name}");
        assert_eq!(member.receiver, None, "{name}");
        assert!(member.type_parameters.is_empty(), "{name}");
        let signature = member.signature.unwrap();
        assert!(signature.parameters.is_empty(), "{name}");
        assert_eq!(signature.result, TypePattern::SelfType, "{name}");
        let (owner, resolved) = native_member_owner(member.native_symbol.unwrap()).unwrap();
        assert_eq!(owner.path, declaration.path);
        assert_eq!(resolved.name, "default");
        assert_eq!(resolved.trait_name, Some("Default"));

        let source = declaration.source.unwrap();
        let program = parse_builtin_declarations(lex(source).unwrap()).unwrap();
        let mut defaults = 0;
        for statement in program.statements {
            if let Stmt::Impl {
                generic_parameters,
                trait_name: Some(trait_name),
                methods,
                ..
            } = statement
                && trait_name == "Default"
            {
                defaults += 1;
                assert_eq!(
                    generic_parameters
                        .iter()
                        .map(|parameter| parameter.name.as_str())
                        .collect::<Vec<_>>(),
                    parameters,
                    "{name}"
                );
                assert!(
                    generic_parameters
                        .iter()
                        .all(|parameter| parameter.bounds.is_empty()),
                    "{name}"
                );
                assert_eq!(methods.len(), 1);
                assert_eq!(methods[0].name, "default");
                assert!(methods[0].parameters.is_empty());
                assert_eq!(methods[0].return_type.as_ref().unwrap().to_string(), "Self");
            }
        }
        assert_eq!(defaults, 1, "{name}");
    }
}

#[test]
fn marked_shared_handle_clone_impls_expose_callable_members() {
    for name in ["Rc", "Weak"] {
        let declaration = builtin(name).unwrap();
        assert!(native_implements(declaration.path, "Clone"));
        let member = declaration.member("clone").expect("declared Clone method");
        assert_eq!(member.trait_name, Some("Clone"));
        assert_eq!(member.receiver, Some(rils_builtins::ReceiverMode::Shared));
        assert_eq!(member.signature.unwrap().result, TypePattern::SelfType);
        let (owner, resolved) = native_member_owner(member.native_symbol.unwrap()).unwrap();
        assert_eq!(owner.path, declaration.path);
        assert_eq!(resolved.trait_name, Some("Clone"));
    }
}
