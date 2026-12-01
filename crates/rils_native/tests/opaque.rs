use rils_native::OpaqueNative;
use rils_syntax::Type;
use rils_value::DynamicValue;

struct Wrapper;

impl OpaqueNative for Wrapper {
    const NAME: &'static str = "Wrapper";
    const PARAMETERS: usize = 1;
}

#[test]
fn opaque_mapping_validates_language_identity_and_concrete_parameters() {
    for ty in [
        Type::I32,
        Type::named("Wrapper"),
        Type::Named {
            name: "Other".into(),
            arguments: vec![Type::I32],
        },
        Type::Named {
            name: "Wrapper".into(),
            arguments: vec![Type::I32, Type::I32],
        },
        Type::Named {
            name: "Wrapper".into(),
            arguments: vec![Type::Unknown],
        },
    ] {
        assert!(Wrapper::layout(&ty).is_err(), "{ty}");
    }

    let ty = Type::Named {
        name: "Wrapper".into(),
        arguments: vec![Type::named("UnresolvedRecursiveNode")],
    };
    let layout = Wrapper::layout(&ty).unwrap();
    assert_eq!(layout.rils_type(), &ty);
    assert!(layout.is_rust_type::<Wrapper>());
    let value = DynamicValue::from_rust(layout, Wrapper).unwrap();
    assert!(Wrapper::clone_borrowed(value.view()).is_err());
}
