//! Canonical source names must not reuse an intrinsic's storage identity.
/// Name of a source type declaration, distinct from an implicitly imported
/// standard type with the same spelling. Existing non-conflicting paths stay stable.
pub fn source_type_path(module: &[String], name: &str) -> String {
    if module.is_empty()
        && (crate::standard_library::builtin_type_name(name).is_some()
            || crate::standard_library::builtin_trait_name(name).is_some())
    {
        format!("crate::{name}")
    } else {
        crate::exports::join_path(&module.join("::"), name)
    }
}
