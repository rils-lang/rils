use rils_frontend::{Type, standard_library::*};

#[test]
fn structural_sequence_members_bind_elements_and_const_lengths() {
    for owner in [
        Type::Array {
            element: Box::new(Type::I32),
            length: 3,
        },
        Type::ArrayParameter {
            element: Box::new(Type::Variable("E".into())),
            length: "L".into(),
        },
        Type::Slice(Box::new(Type::I32)),
    ] {
        let slice = matches!(owner, Type::Slice(_));
        let expected = if slice { "[T]" } else { "[T; N]" };
        assert_eq!(builtin_owner_name(&owner), Some(expected));
        for name in ["len", "is_empty", "contains", "iter"] {
            let member = builtin_member_for_type(&owner, name).unwrap();
            assert_eq!(
                member.native_symbol,
                rils_builtins::builtin(expected)
                    .unwrap()
                    .member(name)
                    .unwrap()
                    .native_symbol
            );
        }
        assert!(builtin_member_for_type(&owner, "push").is_none());
        assert_eq!(
            builtin_member_for_type(&owner, "into_iter").is_none(),
            slice
        );
        let borrowed = Type::Reference {
            mutable: false,
            inner: Box::new(owner.clone()),
        };
        assert!(builtin_member_for_type(&borrowed, "into_iter").is_none());
        if !slice {
            let argument = builtin_type_arguments(&owner).unwrap().1[0].clone();
            assert_eq!(
                builtin_associated_type(&owner, "IntoIterator", "Item"),
                Some(argument)
            );
            assert!(builtin_implements_with(&owner, "IntoIterator", |_, _| {
                false
            }));
        }
    }
    for name in ["Array", "Slice", "core::array::Array", "core::slice::Slice"] {
        assert!(builtin_type_name(name).is_none());
    }
}
