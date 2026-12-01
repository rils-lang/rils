use rils_stdlib::stdlib::fmt::capabilities::requirements;
use rils_syntax::{Type, format::FormatKind};

#[test]
fn declared_format_capabilities_cover_kinds_and_recursive_requirements() {
    let kinds = [
        FormatKind::Display,
        FormatKind::Debug,
        FormatKind::Binary,
        FormatKind::Octal,
        FormatKind::LowerHex,
        FormatKind::UpperHex,
        FormatKind::LowerExp,
        FormatKind::UpperExp,
    ];
    for (ty, allowed) in [
        (
            Type::I32,
            [true, true, true, true, true, true, false, false],
        ),
        (
            Type::F64,
            [true, true, false, false, false, false, true, true],
        ),
        (
            Type::Bool,
            [true, true, false, false, false, false, false, false],
        ),
        (
            Type::Char,
            [true, true, false, false, false, false, false, false],
        ),
        (
            Type::String,
            [true, true, false, false, false, false, false, false],
        ),
        (
            Type::Unit,
            [true, true, false, false, false, false, false, false],
        ),
    ] {
        for (kind, allowed) in kinds.into_iter().zip(allowed) {
            assert_eq!(requirements(&ty, kind).is_some(), allowed, "{ty} {kind:?}");
        }
    }
    for ty in [
        Type::Option(Box::new(Type::I32)),
        Type::Array {
            element: Box::new(Type::I32),
            length: 2,
        },
        Type::Named {
            name: "Vec".into(),
            arguments: vec![Type::I32],
        },
    ] {
        assert_eq!(requirements(&ty, FormatKind::Debug), Some(vec![Type::I32]));
        assert_eq!(requirements(&ty, FormatKind::Display), None);
    }
    assert_eq!(
        requirements(&Type::named("model::Vec"), FormatKind::Debug),
        None
    );
}
