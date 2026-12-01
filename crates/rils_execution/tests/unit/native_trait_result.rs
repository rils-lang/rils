use super::*;
use rils_builtins::TypePattern as Pattern;

#[test]
fn known_outer_shapes_remain_checked_around_unresolved_type_arguments() {
    const ASSOCIATED: Pattern = Pattern::Associated {
        base: &Pattern::SelfType,
        trait_name: Some("Iterator"),
        trait_arguments: &[],
        name: "Item",
        arguments: &[],
    };
    for (pattern, actual, accepted) in [
        (Pattern::Bool, Type::Bool, true),
        (Pattern::Bool, Type::I32, false),
        (Pattern::SelfType, Type::I32, true),
        (
            Pattern::Option(&ASSOCIATED),
            Type::Option(Box::new(Type::I32)),
            true,
        ),
        (Pattern::Option(&ASSOCIATED), Type::I32, false),
        (
            Pattern::Tuple(&[Pattern::Bool, ASSOCIATED]),
            Type::Tuple(vec![Type::Bool, Type::String]),
            true,
        ),
        (
            Pattern::Tuple(&[Pattern::Bool, ASSOCIATED]),
            Type::Tuple(vec![Type::I32, Type::String]),
            false,
        ),
        (
            Pattern::Tuple(&[Pattern::Bool, ASSOCIATED]),
            Type::Tuple(vec![Type::Bool]),
            false,
        ),
        (
            Pattern::Result {
                ok: &Pattern::Generic("T"),
                error: &Pattern::Bool,
            },
            Type::Result(Box::new(Type::String), Box::new(Type::Bool)),
            true,
        ),
        (
            Pattern::Result {
                ok: &Pattern::Generic("T"),
                error: &Pattern::Bool,
            },
            Type::Result(Box::new(Type::String), Box::new(Type::I32)),
            false,
        ),
    ] {
        let expected = shape(pattern);
        assert_eq!(
            crate::types::infer_generic_arguments(&expected, &actual, &mut Default::default())
                .is_ok(),
            accepted,
            "{expected} against {actual}"
        );
    }
}
