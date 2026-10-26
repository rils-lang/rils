use super::*;

impl NativeOwnedContext {
    /// The concrete layout owns the same Copy policy used by ordinary reads.
    /// Its construction checks every field and every enum alternative.
    pub fn type_is_copy(&self, ty: &Type) -> bool {
        self.layout(ty).is_ok_and(|layout| layout.is_copy())
    }
}
