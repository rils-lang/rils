use super::*;

#[test]
fn layout_contracts_require_explicit_storage_and_declared_parameter_identities() {
    let file = syn::parse_file(include_str!("../fixtures/layout_contracts.rs")).unwrap();
    for item in file.items {
        let Item::Mod(module) = item else {
            panic!("fixture module");
        };
        let name = module.ident.to_string();
        let (_, items) = module.content.unwrap();
        let Item::Struct(item) = &items[0] else {
            panic!("fixture struct");
        };
        let result = tokens(item);
        match name.as_str() {
            "hidden_fields" => {
                let metadata = result.unwrap().to_string();
                assert!(metadata.contains("BuiltinLayout :: Inline"));
                assert_eq!(
                    metadata.matches("Generic (\"Element\")").count(),
                    2,
                    "{metadata}"
                );
                assert!(!metadata.contains("path : \"Element\""), "{metadata}");
            }
            "independent" => assert!(
                result
                    .unwrap()
                    .to_string()
                    .contains("BuiltinLayout :: Independent")
            ),
            invalid => assert!(
                result.is_err(),
                "{invalid} must not silently supply a layout contract"
            ),
        }
    }
}
