use super::*;

fn definition(source: &str) -> syn::Result<Definition> {
    let file = syn::parse_file(source)?;
    let module = file
        .items
        .into_iter()
        .find_map(|item| match item {
            Item::Mod(module) if module.content.is_some() => Some(module),
            _ => None,
        })
        .unwrap();
    Definition::parse(syn::parse_quote!(core::fixture), module)
}

#[test]
fn structural_sequence_mapping_emits_actual_types_and_const_binders() {
    let array = definition(include_str!("../../../rils_stdlib/src/stdlib/array.rs")).unwrap();
    let source = array.source().unwrap();
    assert!(!source.contains("pub struct Array"));
    assert!(source.contains("const N : usize"), "{source}");
    assert!(source.contains("[T ; N]"), "{source}");
    assert!(!supports_layout(&array.item));
    let slice = definition(include_str!("../../../rils_stdlib/src/stdlib/slice.rs")).unwrap();
    assert!(!slice.source().unwrap().contains("pub struct Slice"));
    assert!(!supports_layout(&slice.item));
}

#[test]
fn structural_mapping_rejects_owned_slices_and_mismatched_parameters() {
    let source = include_str!("../../../rils_stdlib/src/stdlib/array.rs");
    for invalid in [
        source.replace("#[rils_target([T; N])]", "#[rils_target([T])]"),
        source.replace("#[rils_target([T; N])]", "#[rils_target([U; N])]"),
        source.replace("#[rils_target([T; N])]", "#[rils_target([T; T])]"),
        source.replace("#[rils_target([T; N])]", "#[rils_target([T; 3])]"),
        source.replace("#[rils_target([T; N])]", "#[rils_target(Vec<T>)]"),
    ] {
        assert!(definition(&invalid).is_err(), "{invalid}");
    }
    let slice = include_str!("../../../rils_stdlib/src/stdlib/slice.rs");
    let invalid = slice.replace("pub fn len(&self) -> usize", "pub fn len(&self) -> Self");
    assert!(definition(&invalid).is_err());
}
