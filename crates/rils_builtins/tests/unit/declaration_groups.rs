#[test]
fn declaration_groups_allow_empty_inputs_and_preserve_order() {
    const NONE: &[crate::BuiltinDeclaration] = super::concat_declarations!();
    const EMPTY: &[crate::BuiltinDeclaration] = super::concat_declarations!(&[], &[]);
    const PADDED: &[crate::BuiltinDeclaration] = super::concat_declarations!(
        &[],
        super::integer::DECLARATIONS,
        &[],
        super::float::DECLARATIONS
    );
    assert!(NONE.is_empty());
    assert!(EMPTY.is_empty());
    assert_eq!(
        PADDED.iter().map(|item| item.path).collect::<Vec<_>>(),
        super::integer::DECLARATIONS
            .iter()
            .chain(super::float::DECLARATIONS)
            .map(|item| item.path)
            .collect::<Vec<_>>(),
    );
}

#[test]
fn all_callable_signatures_pair_parameter_names_with_types() {
    let declarations =
        crate::BUILTINS.iter().flat_map(|item| {
            item.signature
                .into_iter()
                .map(|signature| (item.path, signature))
                .chain(item.members.iter().filter_map(|member| {
                    member.signature.map(|signature| (member.name, signature))
                }))
        });
    let intrinsics = crate::INTEGER_INTRINSICS
        .iter()
        .chain(crate::FLOAT_INTRINSICS)
        .map(|item| (item.name, item.signature));
    for (name, signature) in declarations.chain(intrinsics) {
        assert_eq!(
            signature.parameter_names.len(),
            signature.parameters.len(),
            "{name}"
        );
        assert!(
            signature
                .parameter_names
                .iter()
                .all(|name| !name.is_empty() && *name != "self")
        );
    }
}
