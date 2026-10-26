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
