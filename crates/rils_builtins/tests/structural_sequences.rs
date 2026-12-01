use rils_builtins::{ReceiverMode, builtin, builtin_module_members};

#[test]
fn structural_sequence_members_have_their_own_declarations() {
    for owner in ["[T; N]", "[T]"] {
        let declaration = builtin(owner).unwrap();
        assert!(declaration.structural_sequence.is_some());
        assert!(declaration.layout.is_none());
        let source = declaration.source.unwrap();
        assert!(!source.contains("pub struct"));
        for name in ["len", "is_empty", "contains", "iter"] {
            let member = declaration.member(name).unwrap();
            assert_eq!(member.receiver, Some(ReceiverMode::Shared));
            assert_ne!(
                member.native_symbol,
                builtin("Vec").unwrap().member(name).unwrap().native_symbol
            );
        }
        for name in ["push", "pop", "clear", "truncate", "new", "from"] {
            assert!(declaration.member(name).is_none(), "{owner}::{name}");
        }
    }
    assert!(builtin("[T; N]").unwrap().member("into_iter").is_some());
    assert!(builtin("[T]").unwrap().member("into_iter").is_none());
    assert!(!builtin_module_members("core::array").contains(&"Array"));
    assert!(!builtin_module_members("core::slice").contains(&"Slice"));
}
