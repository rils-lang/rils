//! Exact Rust representations selected by a finite declaration-owned instance set.
use std::rc::Rc;

use rils_syntax::Type;
use rils_value::DynamicLayout;

pub trait NativeInstance: Sized + 'static {
    fn native_type() -> Type;

    fn native_layout() -> Rc<DynamicLayout> {
        DynamicLayout::of::<Self>(Self::native_type())
    }
}
