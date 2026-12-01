use rils_syntax::{lex, parse};

#[test]
fn generic_type_defaults_reject_unsupported_positions_and_forward_dependencies() {
    for (source, expected) in [
        (
            include_str!("fixtures/generic_type_defaults/function.rils"),
            "only supported",
        ),
        (
            include_str!("fixtures/generic_type_defaults/implementation.rils"),
            "only supported",
        ),
        (
            include_str!("fixtures/generic_type_defaults/method.rils"),
            "only supported",
        ),
        (
            include_str!("fixtures/generic_type_defaults/trait_method.rils"),
            "only supported",
        ),
        (
            include_str!("fixtures/generic_type_defaults/associated.rils"),
            "only supported",
        ),
        (
            include_str!("fixtures/generic_type_defaults/forward.rils"),
            "earlier parameters",
        ),
        (
            include_str!("fixtures/generic_type_defaults/self.rils"),
            "earlier parameters",
        ),
    ] {
        let error = parse(lex(source).unwrap()).unwrap_err();
        assert!(error.message.contains(expected), "{error:?}");
        assert!(error.span.end > error.span.start);
    }
}
