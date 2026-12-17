//! Type-erased native storage selected by a standard-library declaration.

use std::rc::Rc;

use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicValue, DynamicValueRef};

/// An owning Rust wrapper whose language parameters are stored as dynamic values.
/// Implementations are generated from the wrapper's explicit native mapping.
pub trait OpaqueNative: Sized + 'static {
    const NAME: &'static str;
    const PARAMETERS: usize;

    /// Builds the concrete leaf layout; `Copy` opaque types override this with `DynamicLayout::copy_of`.
    fn make_layout(ty: Type) -> Rc<DynamicLayout> {
        DynamicLayout::of::<Self>(ty)
    }

    /// Validate the complete language type without resolving its indirect children.
    fn layout(ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        let Type::Named { name, arguments } = ty else {
            return Err(format!(
                "expected opaque native type `{}`, found {ty}",
                Self::NAME
            ));
        };
        if name != Self::NAME || arguments.len() != Self::PARAMETERS {
            return Err(format!(
                "expected opaque native type `{}` with {} type arguments, found {ty}",
                Self::NAME,
                Self::PARAMETERS
            ));
        }
        if !ty.is_concrete_type() {
            return Err(format!(
                "opaque native storage requires a concrete type: {ty}"
            ));
        }
        Ok(Self::make_layout(ty.clone()))
    }

    /// Available only when the declaration exports a matching Rust Clone impl.
    fn clone_borrowed(_: DynamicValueRef<'_>) -> Result<DynamicValue, String> {
        Err(format!(
            "opaque native type `{}` does not declare Clone",
            Self::NAME
        ))
    }
}
