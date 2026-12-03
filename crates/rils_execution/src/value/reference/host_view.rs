//! Host type mappings borrow either standalone wrappers or composed leaves.

use super::super::borrowed::Read;
use super::ReferenceValue;
use crate::host_value::RilsHostType;

impl ReferenceValue {
    pub(crate) fn with_host_ref<T: RilsHostType + ?Sized, R>(
        &self,
        callback: impl FnOnce(&T) -> R,
    ) -> Result<R, String> {
        self.with_host_ref_inner(
            callback,
            &mut std::collections::HashSet::from([self as *const Self]),
        )
    }

    fn with_host_ref_inner<T: RilsHostType + ?Sized, R>(
        &self,
        callback: impl FnOnce(&T) -> R,
        visited: &mut std::collections::HashSet<*const ReferenceValue>,
    ) -> Result<R, String> {
        self.with_borrowed_target(|value| match value {
            Read::View(view) if view.layout()?.is_rust_type::<std::rc::Rc<ReferenceValue>>() => {
                view.with_rust::<std::rc::Rc<ReferenceValue>, _>(|reference| {
                    if visited.len() >= 256 || !visited.insert(std::rc::Rc::as_ptr(reference)) {
                        return Err("cyclic or excessively deep reference projection".to_owned());
                    }
                    reference.with_host_ref_inner(callback, visited)
                })?
            }
            Read::Leaf(leaf) if leaf.is_rust_type::<std::rc::Rc<ReferenceValue>>() => {
                leaf.with_rust::<std::rc::Rc<ReferenceValue>, _>(|reference| {
                    if visited.len() >= 256 || !visited.insert(std::rc::Rc::as_ptr(reference)) {
                        return Err("cyclic or excessively deep reference projection".to_owned());
                    }
                    reference.with_host_ref_inner(callback, visited)
                })?
            }
            Read::View(view) => T::with_composed_ref(view, callback),
            Read::Leaf(leaf) => T::with_leaf_ref(&leaf, callback),
            Read::Str(text) => T::with_str_slice(text, callback),
            Read::Host(object) => Err(format!(
                "host object {} has no registered Rust borrow view",
                object.type_definition.name
            )),
        })?
    }
}
