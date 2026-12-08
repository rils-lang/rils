use super::*;

#[test]
fn exported_impl_contract_rejects_missing_unknown_and_duplicate_members() {
    let original = crate::builtin_impls()
        .iter()
        .find(|implementation| !implementation.associated_types.is_empty())
        .expect("exported source implementation with associated type");
    assert_eq!(validate(original), Ok(()));
    let mut missing = original.clone();
    missing.methods.clear();
    assert!(
        validate(&missing)
            .unwrap_err()
            .contains("missing required method")
    );
    let mut missing = original.clone();
    missing.associated_types.clear();
    assert!(
        validate(&missing)
            .unwrap_err()
            .contains("missing required associated type")
    );
    let mut duplicate = original.clone();
    duplicate.methods.push(duplicate.methods[0].clone());
    assert!(
        validate(&duplicate)
            .unwrap_err()
            .contains("duplicate method")
    );
    let mut unknown = original.clone();
    unknown.methods[0].name = "unknown_member".into();
    assert!(validate(&unknown).unwrap_err().contains("unknown method"));
    let mut duplicate = original.clone();
    duplicate
        .associated_types
        .push(duplicate.associated_types[0].clone());
    assert!(
        validate(&duplicate)
            .unwrap_err()
            .contains("duplicate associated type")
    );
}
